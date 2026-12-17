#include "MotorFaders.h"
#include "I2CBus.h"
#include <Preferences.h>

namespace MotorFaders {

// ------------------------------- tuning (from the 2-fader prototype) ----------
static float VMAX = 5.0;      // cruise speed, counts per ms
static float ACC = 0.025;     // acceleration, counts per ms^2
static float KFF = 8.0;       // PWM per (count/ms) of setpoint speed
static float KP = 0.3;        // PWM per count of tracking error
static float KD = 1.0;        // damping
static float FRICTION = 25;   // push added while gliding
static float TAP_PWM = 100, TAP_MAX = 160;
static int MAXPWM = 217;      // 85 %: the motors are rated 10 V and the supply is 12 V
static const int SETTLE_BAND = 12, SETTLE_MS = 50, SETTLE_TIMEOUT_MS = 1500, TAP_PAUSE_MS = 35;
static const int PARK_PWM = 90, PARK_MS = 150, BRAKE_MS = 60, MOVE_TIMEOUT_MS = 4000;

struct Fader {
  uint8_t wiperPin = 0, pwmPin = 0;
  bool invMotor = false;
  int calMin = 80, calMax = 4015;
  float pos = 0, vel = 0;
  float slow = 0;              // pos smoothed over ~50 ms: what a hand move is judged on
  enum State { FREE, MOVING, SETTLING, PARKING, BRAKING } state = FREE;
  float target = 0, sp = 0, spVel = 0;
  int targetPct = 0, parkDir = 0;
  bool commanded = false;      // has been sent somewhere (targetPct is where it should be)
  unsigned long t0 = 0, stillSince = 0;
  int reported = -1;
  float hist[16] = {0};
  uint8_t hi = 0;
  float uf = 0;
  float tapPwm = TAP_PWM;
  unsigned long tapUntil = 0, pauseUntil = 0;
  float posAtTap = 0;
  int tapDir = 0;
  volatile int pctNow = 0;
  volatile uint32_t lastHandMs = 0;
};

static Fader F[NUM_FADERS];
static QueueHandle_t cmdQueue, handQueue;
static volatile bool powered = false, busyCal = false, wantCal = true;
static volatile uint8_t revMask = 0;       // sliders wired the other way round
static volatile bool revChanged = false;
static uint8_t olatA = 0, olatB = 0;       // shadow of the direction chip outputs

struct Cmd { uint8_t idx; uint8_t pct; };

// ------------------------------- direction chip --------------------------------
static void writeA() { I2CBus::writeReg(MCP_MAIN_ADDR, Mcp::OLATA, olatA); }
static void writeB() { I2CBus::writeReg(MCP_MAIN_ADDR, Mcp::OLATA + 1, olatB); }

static void setDir(int idx, bool in1, bool in2) {
  uint8_t a = olatA;
  a &= ~(0b11 << (idx * 2));
  a |= (in1 ? 1 : 0) << (idx * 2);
  a |= (in2 ? 1 : 0) << (idx * 2 + 1);
  if (a != olatA) { olatA = a; writeA(); }
}

void setLcdReset(bool active) {
  // LCD reset is active low
  if (active) olatB &= ~(1 << MCPB_LCD_RES); else olatB |= (1 << MCPB_LCD_RES);
  writeB();
}

static void setStandby(bool run) {
  if (run) olatB |= (1 << MCPB_STBY); else olatB &= ~(1 << MCPB_STBY);
  writeB();
}

// ------------------------------- low level ---------------------------------------
static int readRaw(Fader &f) {                 // median of 7
  int v[7];
  for (int k = 0; k < 7; k++) v[k] = analogRead(f.wiperPin);
  for (int a = 1; a < 7; a++) { int x = v[a], b = a - 1; while (b >= 0 && v[b] > x) { v[b + 1] = v[b]; b--; } v[b + 1] = x; }
  return v[3];
}
static void drive(int idx, float u) {          // -255..255, + = up
  Fader &f = F[idx];
  int s = (int)u;
  if (f.invMotor) s = -s;
  setDir(idx, s > 0, s < 0);
  ledcWrite(f.pwmPin, min(abs(s), MAXPWM));       // never more than ~10 V average on the motor
}
static void brake(int idx) { setDir(idx, true, true); ledcWrite(F[idx].pwmPin, 255); }
static void release(int idx) { drive(idx, 0); }

static float span(Fader &f) { return max(1, f.calMax - f.calMin); }
// position as 0..100 % (not rounded, may go a little past the ends); 0 = bottom, also when the
// slider is wired the other way round (its counts then go down as it goes up)
static bool reversed(Fader &f) { return revMask & (1 << (&f - F)); }
static float exactPct(Fader &f, float counts) {
  float p = (counts - f.calMin) * 100.0f / span(f);
  return reversed(f) ? 100.0f - p : p;
}
static int toPct(Fader &f, float counts) { return constrain((int)lroundf(exactPct(f, counts)), 0, 100); }
static float toCounts(Fader &f, int pct) { return f.calMin + (reversed(f) ? 100 - pct : pct) * span(f) / 100.0f; }

// ------------------------------- calibration -------------------------------------
static int findEnd(int idx, int dir) {
  drive(idx, dir * 120);
  unsigned long start = millis(), still = millis();
  int last = readRaw(F[idx]);
  while (millis() - start < 1500) {
    vTaskDelay(pdMS_TO_TICKS(5));
    int r = readRaw(F[idx]);
    if (abs(r - last) > 4) { last = r; still = millis(); }
    else if (millis() - still > 120) break;
  }
  brake(idx); vTaskDelay(pdMS_TO_TICKS(60)); release(idx); vTaskDelay(pdMS_TO_TICKS(40));
  long sum = 0;
  for (int k = 0; k < 16; k++) sum += readRaw(F[idx]);
  return sum / 16;
}

// works out which way the motor turns, then finds both end stops. false = didn't move
static bool calibrateOne(int idx) {
  Fader &f = F[idx];
  int before = readRaw(f);
  int dirTest = before > 2048 ? -1 : 1;           // test towards the middle
  f.invMotor = false;
  drive(idx, dirTest * 130);
  vTaskDelay(pdMS_TO_TICKS(120));
  release(idx);
  vTaskDelay(pdMS_TO_TICKS(60));
  int after = readRaw(f);
  int moved = after - before;
  if (abs(moved) < 40) return false;              // no motor power (or fader jammed)
  f.invMotor = (moved > 0) != (dirTest > 0);
  int lo = findEnd(idx, -1);
  int hi = findEnd(idx, +1);
  if (hi - lo < 2000) return false;
  f.calMin = lo + 8;
  f.calMax = hi - 8;
  return true;
}

static void saveCal() {
  Preferences p;
  p.begin("faders", false);
  for (int i = 0; i < NUM_FADERS; i++) {
    char k[8];
    snprintf(k, sizeof k, "lo%d", i); p.putInt(k, F[i].calMin);
    snprintf(k, sizeof k, "hi%d", i); p.putInt(k, F[i].calMax);
    snprintf(k, sizeof k, "inv%d", i); p.putBool(k, F[i].invMotor);
  }
  p.end();
}
static void loadCal() {
  Preferences p;
  p.begin("faders", true);
  for (int i = 0; i < NUM_FADERS; i++) {
    char k[8];
    snprintf(k, sizeof k, "lo%d", i); F[i].calMin = p.getInt(k, 80);
    snprintf(k, sizeof k, "hi%d", i); F[i].calMax = p.getInt(k, 4015);
    snprintf(k, sizeof k, "inv%d", i); F[i].invMotor = p.getBool(k, false);
  }
  p.end();
}

static void runCalibration() {
  busyCal = true;
  int startPct[NUM_FADERS];
  for (int i = 0; i < NUM_FADERS; i++) { F[i].pos = readRaw(F[i]); startPct[i] = toPct(F[i], F[i].pos); F[i].state = Fader::FREE; }
  bool all = true, any = false;
  for (int i = 0; i < NUM_FADERS; i++) {
    bool ok = calibrateOne(i);
    all &= ok; any |= ok;
    log_i("fader %d: %s ends %d..%d inv=%d", i + 1, ok ? "ok" : "FAILED", F[i].calMin, F[i].calMax, F[i].invMotor);
  }
  if (all) saveCal(); else loadCal();
  powered = any;
  for (int i = 0; i < NUM_FADERS; i++) {
    F[i].pos = F[i].slow = readRaw(F[i]);
    for (float &h : F[i].hist) h = F[i].pos;
    F[i].reported = toPct(F[i], F[i].pos);
  }
  busyCal = false;
  if (powered)
    for (int i = 0; i < NUM_FADERS; i++) { Cmd c{(uint8_t)i, (uint8_t)startPct[i]}; xQueueSend(cmdQueue, &c, 0); }
}

// ------------------------------- motion --------------------------------------------
static void startMove(int idx, int pct) {
  Fader &f = F[idx];
  pct = constrain(pct, 0, 100);
  f.targetPct = pct;
  f.commanded = true;
  f.target = toCounts(f, pct);
  f.sp = f.pos;
  for (float &h : f.hist) h = f.pos;
  f.vel = 0; f.uf = 0; f.spVel = 0;
  f.state = Fader::MOVING;
  f.t0 = millis();
  f.stillSince = 0;
}

static bool stepSetpoint(Fader &f, float dt) {
  float rem = f.target - f.sp;
  if (fabsf(rem) < 0.5f && fabsf(f.spVel) < 0.05f) { f.sp = f.target; f.spVel = 0; return true; }
  float dir = rem > 0 ? 1.0f : -1.0f;
  float vWant;
  if (f.spVel * dir < 0) vWant = dir * VMAX;
  else if (fabsf(rem) <= f.spVel * f.spVel / (2 * ACC) + 1.0f) vWant = dir * sqrtf(2 * ACC * fabsf(rem));
  else vWant = dir * VMAX;
  float dv = constrain(vWant - f.spVel, -ACC * dt, ACC * dt);
  f.spVel += dv;
  f.sp += f.spVel * dt;
  if ((dir > 0 && f.sp >= f.target) || (dir < 0 && f.sp <= f.target)) { f.sp = f.target; f.spVel = 0; return true; }
  return false;
}

static void track(int idx) {
  Fader &f = F[idx];
  float e = f.sp - f.pos;
  float u = KFF * f.spVel + KP * e + KD * (f.spVel - f.vel);
  if (fabsf(f.spVel) > 0.05f) {
    float fade = constrain(1.0f - fabsf(f.vel) / 1.5f, 0.3f, 1.0f);
    u += (f.spVel > 0 ? 1 : -1) * FRICTION * fade;
  }
  u = constrain(u, -MAXPWM, MAXPWM);
  f.uf += 0.3f * (u - f.uf);
  drive(idx, f.uf);
}

static void finishMove(int idx) {
  Fader &f = F[idx];
  f.state = Fader::BRAKING;
  f.t0 = millis();
  brake(idx);
  f.slow = f.pos;
  f.reported = toPct(f, f.pos);
}

static void control(int idx, float dt) {
  Fader &f = F[idx];
  f.pos += 0.4f * (readRaw(f) - f.pos);
  f.slow += 0.02f * (f.pos - f.slow);
  float old = f.hist[(f.hi + 6) & 15];
  f.hist[f.hi] = f.pos;
  f.hi = (f.hi + 1) & 15;
  f.vel += 0.2f * (((f.pos - old) / (10.0f * dt)) - f.vel);
  f.pctNow = toPct(f, f.pos);
  unsigned long now = millis();

  switch (f.state) {
    case Fader::FREE: {
      release(idx);
      // Judged on the smoothed reading and only past a full 1 %, so noise on the wiper doesn't
      // count as a hand move (it would flicker the volume, and the console doesn't drive a
      // fader for 1.2 s after a hand move, so the motor would never move it)
      float exact = exactPct(f, f.slow);
      int p = constrain((int)lroundf(exact), 0, 100);
      if (f.reported < 0 || (p != f.reported && fabsf(exact - f.reported) > 1.0f)) {
        f.reported = p;
        f.lastHandMs = now;
        HandMove ev{(uint8_t)idx, (uint8_t)p};
        xQueueSend(handQueue, &ev, 0);
      }
      break;
    }
    case Fader::MOVING:
      if (now - f.t0 > MOVE_TIMEOUT_MS) { finishMove(idx); break; }
      if (stepSetpoint(f, dt)) {
        if (f.targetPct == 0 || f.targetPct == 100) {   // push on into the end stop (the way the counts go)
          f.state = Fader::PARKING;
          f.parkDir = f.target > (f.calMin + f.calMax) / 2.0f ? 1 : -1;
          f.t0 = now;
        }
        else { f.state = Fader::SETTLING; f.t0 = now; f.stillSince = 0; f.tapUntil = f.pauseUntil = 0; f.tapDir = 0; }
      }
      track(idx);
      break;

    case Fader::SETTLING: {
      float e = f.target - f.pos;
      if (now < f.tapUntil) { drive(idx, f.tapDir * f.tapPwm); break; }
      release(idx);
      if (now < f.pauseUntil) break;
      if (f.tapDir != 0) {
        float moved = (f.pos - f.posAtTap) * f.tapDir;
        if (moved < 3) f.tapPwm = min(f.tapPwm + 10, TAP_MAX);
        else if (e * f.tapDir < -SETTLE_BAND) f.tapPwm = max(f.tapPwm - 10, 40.0f);
        f.tapDir = 0;
      }
      if (fabsf(e) <= SETTLE_BAND) {
        if (fabsf(f.vel) < 0.25f) { if (!f.stillSince) f.stillSince = now; } else f.stillSince = 0;
        if (f.stillSince && now - f.stillSince >= SETTLE_MS) { finishMove(idx); break; }
      } else if (fabsf(f.vel) < 0.25f) {
        int ms = constrain((int)(fabsf(e) / 20.0f) + 2, 2, 6);
        f.tapDir = e > 0 ? 1 : -1;
        f.posAtTap = f.pos;
        f.tapUntil = now + ms;
        f.pauseUntil = f.tapUntil + TAP_PAUSE_MS;
        f.stillSince = 0;
        drive(idx, f.tapDir * f.tapPwm);
      }
      if (now - f.t0 > SETTLE_TIMEOUT_MS) finishMove(idx);
      break;
    }
    case Fader::PARKING:
      drive(idx, f.parkDir * PARK_PWM);
      if (now - f.t0 > PARK_MS) finishMove(idx);
      break;

    case Fader::BRAKING:
      if (now - f.t0 < BRAKE_MS) brake(idx);
      else { release(idx); f.state = Fader::FREE; }
      break;
  }
}

// is the 12 V supply back? a tiny nudge on fader 1 tells us
static bool probePower() {
  Fader &f = F[0];
  int before = readRaw(f);
  int dir = before > 2048 ? -1 : 1;
  drive(0, dir * 140);
  vTaskDelay(pdMS_TO_TICKS(60));
  release(0);
  vTaskDelay(pdMS_TO_TICKS(40));
  return abs(readRaw(f) - before) > 30;
}

static void task(void *) {
  unsigned long lastUs = micros();
  unsigned long lastProbe = millis();
  for (;;) {
    if (wantCal) { wantCal = false; runCalibration(); lastUs = micros(); }

    if (revChanged && !busyCal) {
      // a slider now reads the other way round: what it reads now isn't a hand move, and a
      // fader that was sent somewhere goes back to that level from the other end
      revChanged = false;
      for (int i = 0; i < NUM_FADERS; i++) {
        F[i].reported = toPct(F[i], F[i].slow);
        if (powered && F[i].commanded && F[i].state == Fader::FREE) startMove(i, F[i].targetPct);
      }
    }

    Cmd c;
    while (xQueueReceive(cmdQueue, &c, 0) == pdTRUE)
      if (c.idx < NUM_FADERS && powered && !busyCal) startMove(c.idx, c.pct);

    unsigned long nowUs = micros();
    float dt = (nowUs - lastUs) / 1000.0f;
    lastUs = nowUs;
    if (dt > 0 && dt < 50) for (int i = 0; i < NUM_FADERS; i++) control(i, dt);

    if (!powered && millis() - lastProbe > 20000) {   // supply missing: check now and then
      lastProbe = millis();
      bool idle = true;
      for (int i = 0; i < NUM_FADERS; i++) if (millis() - F[i].lastHandMs < 5000) idle = false;
      if (idle && probePower()) wantCal = true;
    }
    vTaskDelay(1);
  }
}

// ------------------------------- public ---------------------------------------------
void begin() {
  cmdQueue = xQueueCreate(16, sizeof(Cmd));
  handQueue = xQueueCreate(32, sizeof(HandMove));
  // direction chip: GPA all outputs (low = motors coast), GPB0/1 outputs
  I2CBus::writeReg(MCP_MAIN_ADDR, Mcp::IOCON, 0x00);
  olatA = 0;
  olatB = (1 << MCPB_LCD_RES);          // screens out of reset, drivers in standby
  writeA(); writeB();
  I2CBus::writeReg(MCP_MAIN_ADDR, Mcp::IODIRA, 0x00);
  I2CBus::writeReg(MCP_MAIN_ADDR, Mcp::IODIRA + 1, 0xFC);   // GPB2..7 inputs

  analogReadResolution(12);
  loadCal();
  for (int i = 0; i < NUM_FADERS; i++) {
    F[i].wiperPin = PIN_WIPER[i];
    F[i].pwmPin = PIN_PWM[i];
    analogSetPinAttenuation(F[i].wiperPin, ADC_11db);
    ledcAttach(F[i].pwmPin, 20000, 8);
    ledcWrite(F[i].pwmPin, 0);
    F[i].pos = F[i].slow = readRaw(F[i]);
    F[i].pctNow = toPct(F[i], F[i].pos);
  }
  setStandby(true);
  xTaskCreatePinnedToCore(task, "faders", 6144, nullptr, 5, nullptr, 1);
}

void setReverse(uint8_t mask) {
  if ((mask & 0x0F) == revMask) return;
  revMask = mask & 0x0F;
  revChanged = true;            // the task puts each fader back where it should be
}

void moveTo(int idx, int pct) {
  if (idx < 0 || idx >= NUM_FADERS) return;
  Cmd c{(uint8_t)idx, (uint8_t)constrain(pct, 0, 100)};
  xQueueSend(cmdQueue, &c, 0);
}
int position(int idx) { return (idx >= 0 && idx < NUM_FADERS) ? F[idx].pctNow : 0; }
bool isBusy(int idx) { return idx >= 0 && idx < NUM_FADERS && F[idx].state != Fader::FREE; }
bool motorsPowered() { return powered; }
void recalibrate() { wantCal = true; }
bool calibrating() { return busyCal || wantCal; }
bool pollHandMove(HandMove &ev) { return xQueueReceive(handQueue, &ev, 0) == pdTRUE; }
uint32_t msSinceHandMove(int idx) { return (idx >= 0 && idx < NUM_FADERS) ? millis() - F[idx].lastHandMs : UINT32_MAX; }

}  // namespace MotorFaders
