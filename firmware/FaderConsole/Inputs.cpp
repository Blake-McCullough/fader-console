#include "Inputs.h"
#include "Config.h"
#include "I2CBus.h"
#include "Settings.h"

namespace Inputs {

// ------------------------------- encoder (interrupt driven) ------------------------
static volatile int32_t encCount = 0;
static volatile uint8_t encState = 0;
static const int8_t QDEC[16] = {0, -1, 1, 0, 1, 0, 0, -1, -1, 0, 0, 1, 0, 1, -1, 0};

static void IRAM_ATTR encIsr() {
  uint8_t s = (digitalRead(PIN_ENC_A) << 1) | digitalRead(PIN_ENC_B);
  encCount += QDEC[(encState << 2) | s];
  encState = s;
}

static int32_t encUsed = 0;
static bool swDown = false, swLongSent = false, swTurned = false;   // swTurned: turned while held down
static uint32_t swChangeMs = 0, swDownMs = 0;

// ------------------------------- button boards ----------------------------------------
static uint8_t boardAddr[7];
static int boards = 0;
static uint16_t lastBits[7];
static uint32_t lastScan = 0, lastPoll = 0;

static constexpr int QN = 32;
static Event q[QN];
static int qh = 0, qt = 0;
static void push(EvType t, int v) {
  int n = (qh + 1) % QN;
  if (n == qt) return;              // full: drop
  q[qh].type = t; q[qh].value = v; qh = n;
}

static void setupBoard(uint8_t addr) {
  I2CBus::writeReg(addr, Mcp::IOCON, 0x44);          // MIRROR interrupts, open-drain INT
  I2CBus::writeReg16(addr, Mcp::IODIRA, 0xFFFF);      // all inputs
  I2CBus::writeReg16(addr, Mcp::GPPUA, 0xFFFF);       // pull-ups (buttons to GND)
  I2CBus::writeReg16(addr, Mcp::IPOLA, 0x0000);
  I2CBus::writeReg16(addr, Mcp::INTCONA, 0x0000);     // interrupt on any change
  I2CBus::writeReg16(addr, Mcp::GPINTENA, 0xFFFF);
}

static void scanBoards() {
  boards = 0;
  for (uint8_t a = 0x21; a <= 0x27; a++) {
    if (I2CBus::present(a)) {
      boardAddr[boards] = a;
      setupBoard(a);
      uint16_t v = 0xFFFF;
      I2CBus::readReg16(a, Mcp::GPIOA, v);
      lastBits[boards] = v;
      boards++;
    }
  }
}

void begin() {
  pinMode(PIN_ENC_A, INPUT_PULLUP);
  pinMode(PIN_ENC_B, INPUT_PULLUP);
  pinMode(PIN_ENC_SW, INPUT_PULLUP);
  pinMode(PIN_BTN_INT, INPUT_PULLUP);
  encState = (digitalRead(PIN_ENC_A) << 1) | digitalRead(PIN_ENC_B);
  attachInterrupt(PIN_ENC_A, encIsr, CHANGE);
  attachInterrupt(PIN_ENC_B, encIsr, CHANGE);
  scanBoards();
  lastScan = millis();
}

void poll() {
  uint32_t now = millis();
  // encoder turns -> detents
  int32_t c = encCount;
  int steps = settings.encStepsPerDetent;
  int32_t det = (c - encUsed) / steps;
  if (det != 0) {
    encUsed += det * steps;
    if (settings.encReverse) det = -det;
    // turned while the knob is pressed in: "press and turn" (no click or long press for that press)
    if (swDown && !swLongSent) { swTurned = true; push(EvType::PressTurn, det); }
    else push(EvType::Turn, det);
  }

  // encoder button: click (released < 600 ms) or long press (held 600 ms without turning)
  bool down = digitalRead(PIN_ENC_SW) == LOW;
  if (down != swDown && now - swChangeMs > 25) {
    swDown = down; swChangeMs = now;
    if (down) { swDownMs = now; swLongSent = false; swTurned = false; }
    else if (!swLongSent && !swTurned) push(EvType::Click, 0);
  }
  if (swDown && !swLongSent && !swTurned && now - swDownMs > 600) { swLongSent = true; push(EvType::LongPress, 0); }

  // button boards: read when INT is low, or every 50 ms anyway
  if (boards && (digitalRead(PIN_BTN_INT) == LOW || now - lastPoll > 50)) {
    lastPoll = now;
    for (int b = 0; b < boards; b++) {
      uint16_t v;
      if (!I2CBus::readReg16(boardAddr[b], Mcp::GPIOA, v)) continue;
      uint16_t changed = v ^ lastBits[b];
      for (int k = 0; k < 16; k++)
        if (changed & (1 << k)) push((v & (1 << k)) ? EvType::ButtonUp : EvType::ButtonDown, b * 16 + k);
      lastBits[b] = v;
    }
  }
  if (now - lastScan > 5000) {     // boards plugged in later get picked up
    lastScan = now;
    int before = boards;
    if (boards == 0) scanBoards();
    (void)before;
  }
}

bool next(Event &ev) {
  if (qt == qh) return false;
  ev = q[qt];
  qt = (qt + 1) % QN;
  return true;
}

int buttonBoards() { return boards; }
bool encoderHeld() { return swDown; }

}  // namespace Inputs
