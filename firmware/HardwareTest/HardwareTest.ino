// Fader Console - hardware test for PCB v1.4 (ESP32-S3-DevKitC-1 N16R8)
//
// Flash this instead of the normal firmware to check a newly built board, then flash FaderConsole again.
// Open the Serial Monitor at 115200 baud: it prints a report, and "h" lists the commands.
//
// Without a serial monitor:  click the encoder = motor test,  hold the encoder = screen colour test.
// The motors only ever move when you ask for the motor test.

#include <Arduino.h>
#include <Wire.h>
#include <SPI.h>
#include <Adafruit_GFX.h>
#include <Adafruit_ST7735.h>
#include <Adafruit_NeoPixel.h>
#include <Adafruit_ILI9341.h>
#include "ST7796.h"

// ---- things you might want to change ------------------------------------------------
bool smallInvert = true;          // 0.96" IPS screens: colours inverted (most need this)
bool mainIsSt7796 = false;        // main screen: false = 2.8" / 3.2" ILI9341 (240x320), true = 3.5" ST7796 (320x480). "M" switches
bool mainInvert = false;          // main screen colours inverted (TN ILI9341: off, IPS ST7796: usually on). "I" switches
uint32_t mainSpeed = 20000000;   // main screen SPI clock; long jumper wires may need 10 MHz. "S" switches 40 / 20 / 10
bool mainBgr = true;              // ST7796 only: swap if red and blue come out the wrong way round
uint8_t mainRotation = 0;         // 0 / 2 portrait, 1 / 3 landscape
const int LED_COUNT = 8;          // LEDs on the strip (J5); needs the board's 5 V regulator
const int MOTOR_PWM = 150;        // test speed, 0..255 (the motors are rated 10 V, the supply is 12 V)

// ---- pins (same as FaderConsole/Config.h) ------------------------------------------
const int NF = 4;
const uint8_t PIN_WIPER[NF] = {4, 5, 6, 7};
const uint8_t PIN_PWM[NF] = {15, 16, 17, 18};
const uint8_t MCP_ADDR = 0x20;                     // GPA0..7 = F1 IN1,IN2 .. F4 IN1,IN2
const uint8_t MCPB_STBY = 0, MCPB_LCD_RES = 1;     // GPB0 drivers standby, GPB1 screen reset
const uint8_t PIN_ENC_A = 8, PIN_ENC_B = 9, PIN_ENC_SW = 10;
const uint8_t PIN_SPI_SCK = 12, PIN_SPI_MOSI = 11, PIN_LCD_DC = 13, PIN_LCD_BLK = 14;
const uint8_t PIN_CS_FADER[NF] = {1, 2, 42, 41};
const uint8_t PIN_CS_MAIN = 40;
const uint8_t PIN_SDA = 47, PIN_SCL = 21, PIN_BTN_INT = 39;
const uint8_t PIN_LED_DATA = 3;

// MCP23017 registers (IOCON.BANK = 0)
const uint8_t R_IODIRA = 0x00, R_IODIRB = 0x01, R_IOCON = 0x0A, R_OLATA = 0x14, R_OLATB = 0x15;

// ---- state ---------------------------------------------------------------------------
SPIClass spi(FSPI);
Adafruit_ST7735 *small[NF];
Adafruit_SPITFT *mainLcd = nullptr;   // whichever main screen driver is in use
ST7796 *st7796 = nullptr;
Adafruit_ILI9341 *ili9341 = nullptr;
Adafruit_NeoPixel strip(LED_COUNT, PIN_LED_DATA, NEO_GRB + NEO_KHZ800);

bool mcpOk = false, pullupsOk = false, wireStarted = false;
uint8_t olatA = 0, olatB = 0;
String i2cList = "";
int wiperMin[NF], wiperMax[NF], wiperShown[NF];
String motorResult[NF] = {"not tested", "not tested", "not tested", "not tested"};
bool streamWipers = false;
uint8_t backlight = 200;

volatile int32_t encCount = 0;
volatile uint8_t encState = 0;
const int8_t QDEC[16] = {0, -1, 1, 0, 1, 0, 0, -1, -1, 0, 0, 1, 0, 1, -1, 0};

// ---- colours --------------------------------------------------------------------------
const uint16_t BLACK = 0x0000, WHITE = 0xFFFF, RED = 0xF800, GREEN = 0x07E0, BLUE = 0x001F,
               YELLOW = 0xFFE0, CYAN = 0x07FF, GREY = 0x8410, ORANGE = 0xFC00;
const uint16_t FADER_COL[NF] = {RED, GREEN, BLUE, YELLOW};

// ======================================================================================
// small helpers
// ======================================================================================
static void IRAM_ATTR encIsr() {
  uint8_t s = (digitalRead(PIN_ENC_A) << 1) | digitalRead(PIN_ENC_B);
  encCount += QDEC[(encState << 2) | s];
  encState = s;
}

static bool mcpWrite(uint8_t reg, uint8_t v) {
  Wire.beginTransmission(MCP_ADDR);
  Wire.write(reg);
  Wire.write(v);
  return Wire.endTransmission() == 0;
}

static bool mcpRead(uint8_t reg, uint8_t &v) {
  Wire.beginTransmission(MCP_ADDR);
  Wire.write(reg);
  if (Wire.endTransmission(false) != 0) return false;
  if (Wire.requestFrom(MCP_ADDR, (uint8_t)1) != 1) return false;
  v = Wire.read();
  return true;
}

static int readWiper(int i) {
  long sum = 0;
  for (int k = 0; k < 8; k++) sum += analogRead(PIN_WIPER[i]);
  return sum / 8;
}

static void line(const char *tag, const String &text) {
  Serial.printf("[%s] %s\n", tag, text.c_str());
}

// ======================================================================================
// motors (TB6612: IN1/IN2 on the MCP23017, PWM on the ESP32, standby on GPB0)
// ======================================================================================
static void setStandby(bool run) {
  if (run) olatB |= (1 << MCPB_STBY); else olatB &= ~(1 << MCPB_STBY);
  mcpWrite(R_OLATB, olatB);
}

static void setLcdReset(bool active) {   // active low
  if (active) olatB &= ~(1 << MCPB_LCD_RES); else olatB |= (1 << MCPB_LCD_RES);
  mcpWrite(R_OLATB, olatB);
}

// s: -255..255. + = IN1 high, IN2 low
static void drive(int i, int s) {
  uint8_t a = olatA & ~(0b11 << (i * 2));
  if (s > 0) a |= 1 << (i * 2);
  if (s < 0) a |= 1 << (i * 2 + 1);
  if (a != olatA) { olatA = a; mcpWrite(R_OLATA, olatA); }
  ledcWrite(PIN_PWM[i], min(abs(s), 255));
}

static void brake(int i) {
  olatA |= 0b11 << (i * 2);
  mcpWrite(R_OLATA, olatA);
  ledcWrite(PIN_PWM[i], 255);
}

static void stopAll() {
  for (int i = 0; i < NF; i++) { drive(i, 0); }
  setStandby(false);
}

// drive until the wiper stops changing; returns the reading there
static int runToEnd(int i, int s) {
  drive(i, s);
  uint32_t start = millis(), still = millis();
  int last = readWiper(i);
  while (millis() - start < 1500) {
    delay(5);
    int r = readWiper(i);
    if (abs(r - last) > 6) { last = r; still = millis(); }
    else if (millis() - still > 150) break;
  }
  brake(i); delay(60); drive(i, 0); delay(40);
  return readWiper(i);
}

static void moveNear(int i, int target, int sUp) {   // sUp = drive sign that raises the reading
  uint32_t start = millis();
  while (millis() - start < 1500) {
    int r = readWiper(i);
    if (abs(r - target) < 150) break;
    drive(i, (r < target ? sUp : -sUp) * 120);
    delay(5);
  }
  brake(i); delay(40); drive(i, 0);
}

static void showMotorStatus(const char *msg);   // below

static String testMotor(int i) {
  int before = readWiper(i);
  int dir = before > 2048 ? -1 : 1;              // nudge towards the middle first
  int moved = 0;
  for (int pwm : {MOTOR_PWM, 220}) {
    drive(i, dir * pwm);
    delay(150);
    brake(i); delay(40); drive(i, 0); delay(60);
    moved = readWiper(i) - before;
    if (abs(moved) >= 40) break;
  }
  if (abs(moved) < 40) return "FAIL: didn't move";
  bool reversed = (moved > 0) != (dir > 0);
  int sUp = reversed ? -1 : 1;
  int lo = runToEnd(i, -sUp * MOTOR_PWM);
  int hi = runToEnd(i, sUp * MOTOR_PWM);
  moveNear(i, 2048, sUp);
  String r = (hi - lo > 3000) ? "OK" : "SHORT TRAVEL";
  r += " " + String(lo) + ".." + String(hi);
  if (reversed) r += " (motor wired reversed, the firmware copes)";
  return r;
}

static void motorTest(int only) {   // only = 0..3, or -1 for all
  if (!mcpOk) {
    line("FAIL", "Motor test needs the MCP23017 (I/O chip) - not found on I2C");
    return;
  }
  Serial.println("\nMotor test: hands off the faders.");
  showMotorStatus("Testing motors...");
  setStandby(true);
  delay(20);
  int okCount = 0, tested = 0;
  for (int i = 0; i < NF; i++) {
    if (only >= 0 && i != only) continue;
    tested++;
    motorResult[i] = testMotor(i);
    if (motorResult[i].startsWith("OK")) okCount++;
    line(motorResult[i].startsWith("OK") ? "PASS" : "FAIL", "Fader " + String(i + 1) + " motor: " + motorResult[i]);
  }
  stopAll();
  if (okCount == 0 && tested > 1)
    line("HINT", "No motor moved: is 12 V connected? Check the input diodes, fuse F1, and TB6612 standby (GPB0).");
  showMotorStatus(nullptr);
}

// ======================================================================================
// screens
// ======================================================================================
static void smallPattern(int i) {
  Adafruit_ST7735 &t = *small[i];
  t.fillScreen(FADER_COL[i]);
  t.drawRect(0, 0, t.width(), t.height(), WHITE);      // all four edges should be visible
  t.drawRect(2, 2, t.width() - 4, t.height() - 4, BLACK);
  t.setTextColor(BLACK);
  t.setTextSize(6);
  t.setCursor(24, 50);
  t.print(i + 1);
  t.setTextSize(1);
  t.setCursor(18, 130);
  t.print("FADER ");
  t.print(i + 1);
}

static void mainPattern() {
  if (!mainLcd) return;
  Adafruit_SPITFT &m = *mainLcd;
  int w = m.width(), h = m.height();
  m.fillScreen(BLACK);
  int bh = h / 4;
  m.fillRect(0, 0, w, bh, RED);
  m.fillRect(0, bh, w, bh, GREEN);
  m.fillRect(0, bh * 2, w, bh, BLUE);
  m.drawRect(0, 0, w, h, WHITE);
  m.setTextSize(3);
  m.setTextColor(WHITE);
  m.setCursor(12, 12);          m.print("RED");
  m.setCursor(12, bh + 12);     m.print("GREEN");
  m.setCursor(12, bh * 2 + 12); m.print("BLUE");
  m.setTextSize(2);
  m.setCursor(12, bh * 3 + 12);
  m.printf("MAIN SCREEN %dx%d", w, h);
  m.setTextSize(1);
  m.setCursor(12, bh * 3 + 36);
  m.print("White border on all 4 edges?");
}

static void screensPattern() {
  for (int i = 0; i < NF; i++) smallPattern(i);
  mainPattern();
}

static void initScreens() {
  static bool pinsDone = false;
  if (!pinsDone) {
    pinsDone = true;
    ledcAttach(PIN_LCD_BLK, 5000, 8);
    ledcWrite(PIN_LCD_BLK, backlight);
    for (int i = 0; i < NF; i++) { pinMode(PIN_CS_FADER[i], OUTPUT); digitalWrite(PIN_CS_FADER[i], HIGH); }
    pinMode(PIN_CS_MAIN, OUTPUT);
    digitalWrite(PIN_CS_MAIN, HIGH);
    spi.begin(PIN_SPI_SCK, -1, PIN_SPI_MOSI, -1);
  }

  if (mcpOk) { setLcdReset(true); delay(20); setLcdReset(false); delay(150); }

  for (int i = 0; i < NF; i++) {
    if (!small[i]) small[i] = new Adafruit_ST7735(&spi, PIN_CS_FADER[i], PIN_LCD_DC, -1);
    small[i]->initR(smallInvert ? INITR_MINI160x80_PLUGIN : INITR_MINI160x80);
    small[i]->setSPISpeed(27000000);
    small[i]->setRotation(0);
  }
  if (mainIsSt7796) {
    if (!st7796) st7796 = new ST7796(&spi, PIN_CS_MAIN, PIN_LCD_DC);
    st7796->bgr = mainBgr;
    st7796->begin(mainSpeed);
    mainLcd = st7796;
  } else {
    if (!ili9341) ili9341 = new Adafruit_ILI9341(&spi, PIN_LCD_DC, PIN_CS_MAIN, -1);   // reset comes from the I/O chip
    ili9341->begin(mainSpeed);
    mainLcd = ili9341;
  }
  mainLcd->setRotation(mainRotation);
  mainLcd->invertDisplay(mainInvert);
}

// ---- live view ---------------------------------------------------------------------------
static void smallFrame(int i) {
  Adafruit_ST7735 &t = *small[i];
  t.fillScreen(BLACK);
  t.setTextSize(2);
  t.setTextColor(FADER_COL[i], BLACK);
  t.setCursor(28, 4);
  t.printf("F%d", i + 1);
  t.drawRect(19, 39, 42, 114, WHITE);
  wiperShown[i] = -1000;
}

static void smallValue(int i, int v) {
  if (abs(v - wiperShown[i]) < 12) return;
  wiperShown[i] = v;
  Adafruit_ST7735 &t = *small[i];
  t.setTextSize(1);
  t.setTextColor(WHITE, BLACK);
  t.setCursor(28, 26);
  t.printf("%4d", v);
  int fill = (long)v * 112 / 4095;
  t.fillRect(20, 40, 40, 112 - fill, BLACK);
  t.fillRect(20, 40 + 112 - fill, 40, fill, FADER_COL[i]);
}

const int ROWS = 13;
String rowText[ROWS];
uint16_t rowColour[ROWS];

static void mainText(int row, uint16_t col, const char *fmt, ...) {
  if (!mainLcd || row < 0 || row >= ROWS) return;
  char buf[48];
  va_list ap;
  va_start(ap, fmt);
  vsnprintf(buf, sizeof buf, fmt, ap);
  va_end(ap);
  if (rowText[row] == buf && rowColour[row] == col) return;   // only redraw lines that changed
  rowText[row] = buf;
  rowColour[row] = col;
  int cols = mainLcd->width() / 12;
  String s(buf);
  while ((int)s.length() < cols) s += ' ';
  mainLcd->setTextSize(2);
  mainLcd->setTextColor(col, BLACK);
  int step = min(22, (mainLcd->height() - 90) / 13);   // fits portrait and landscape
  mainLcd->setCursor(0, 40 + row * step);
  mainLcd->print(s.substring(0, cols));
}

static void mainFrame() {
  if (!mainLcd) return;
  Adafruit_SPITFT &m = *mainLcd;
  m.fillScreen(BLACK);
  for (int r = 0; r < ROWS; r++) rowText[r] = "\x01";   // force every line to redraw
  m.fillRect(0, 0, m.width(), 30, GREY);
  m.setTextSize(2);
  m.setTextColor(WHITE);
  m.setCursor(8, 8);
  m.print("FADER CONSOLE TEST");
  int y = m.height() - 40, w = m.width() / 3;   // colour check along the bottom
  m.fillRect(0, y, w, 40, RED);
  m.fillRect(w, y, w, 40, GREEN);
  m.fillRect(w * 2, y, m.width() - w * 2, 40, BLUE);
  m.setTextColor(WHITE);
  m.setCursor(6, y + 12);         m.print("RED");
  m.setCursor(w + 6, y + 12);     m.print("GREEN");
  m.setCursor(w * 2 + 6, y + 12); m.print("BLUE");
}

static void showMotorStatus(const char *msg) {
  if (msg) { mainText(8, ORANGE, "%s", msg); mainText(9, ORANGE, " "); return; }
  String a = "", b = "";
  for (int i = 0; i < NF; i++) {
    String r = motorResult[i].startsWith("OK") ? "ok" : motorResult[i].startsWith("not") ? "-" : "NO";
    (i < 2 ? a : b) += "M" + String(i + 1) + ":" + r + " ";
  }
  mainText(8, WHITE, "Motor %s", a.c_str());
  mainText(9, WHITE, "      %s", b.c_str());
}

static void liveFrames() {
  for (int i = 0; i < NF; i++) smallFrame(i);
  mainFrame();
  mainText(0, mcpOk ? GREEN : RED, "I/O chip: %s", mcpOk ? "OK" : "MISSING");
  mainText(1, WHITE, "I2C: %s", i2cList.length() ? i2cList.c_str() : "nothing found");
  showMotorStatus(nullptr);
  mainText(11, CYAN, "Click: motor test");
  mainText(12, CYAN, "Hold: screen colours");
}

static void liveUpdate() {
  int32_t det = encCount / 4;
  bool sw = digitalRead(PIN_ENC_SW) == LOW;
  mainText(2, WHITE, "Enc %+ld btn %s", (long)det, sw ? "DOWN" : "up");
  mainText(3, WHITE, "Btn INT: %s", digitalRead(PIN_BTN_INT) ? "high" : "LOW");
  int v[NF];
  for (int i = 0; i < NF; i++) {
    v[i] = readWiper(i);
    wiperMin[i] = min(wiperMin[i], v[i]);
    wiperMax[i] = max(wiperMax[i], v[i]);
    smallValue(i, v[i]);
  }
  mainText(4, WHITE, "F1 %4d   F2 %4d", v[0], v[1]);
  mainText(5, WHITE, "F3 %4d   F4 %4d", v[2], v[3]);
  String full = "";
  for (int i = 0; i < NF; i++) full += (wiperMax[i] - wiperMin[i] > 3500) ? "Y" : ".";
  mainText(6, WHITE, "Full travel: %s", full.c_str());
  if (streamWipers) Serial.printf("wipers %4d %4d %4d %4d   encoder %+ld %s\n", v[0], v[1], v[2], v[3], (long)det, sw ? "DOWN" : "");
}

// ======================================================================================
// checks
// ======================================================================================
static void checkChip() {
  Serial.println("\n=== Fader Console hardware test (PCB v1.4) ===");
  line("INFO", String(ESP.getChipModel()) + " rev " + ESP.getChipRevision() + ", " + ESP.getChipCores() +
                   " cores, " + ESP.getCpuFreqMHz() + " MHz");
  uint32_t flash = ESP.getFlashChipSize() >> 20, psram = ESP.getPsramSize() >> 20;
  line(flash >= 16 ? "PASS" : "WARN", "Flash " + String(flash) + " MB (N16R8 has 16; check Tools > Flash Size)");
  line(psram >= 7 ? "PASS" : "WARN", "PSRAM " + String(psram) + " MB (N16R8 has 8; check Tools > PSRAM = OPI PSRAM)");
}

static void checkI2C() {
  // before the bus starts: the two 4.7k pull-ups should hold both lines high
  if (wireStarted) Wire.end();
  pinMode(PIN_SDA, INPUT);
  pinMode(PIN_SCL, INPUT);
  delay(2);
  pullupsOk = digitalRead(PIN_SDA) && digitalRead(PIN_SCL);
  line(pullupsOk ? "PASS" : "FAIL", String("I2C lines idle high (pull-ups R2/R3): SDA ") +
                                        (digitalRead(PIN_SDA) ? "high" : "LOW") + ", SCL " + (digitalRead(PIN_SCL) ? "high" : "LOW"));

  Wire.begin(PIN_SDA, PIN_SCL, 100000);
  wireStarted = true;
  Wire.setTimeOut(20);
  i2cList = "";
  bool buttons = false;
  for (uint8_t a = 0x08; a < 0x78; a++) {
    Wire.beginTransmission(a);
    if (Wire.endTransmission() == 0) {
      char b[8];
      snprintf(b, sizeof b, "0x%02X ", a);
      i2cList += b;
      if (a >= 0x21 && a <= 0x27) buttons = true;
    }
  }
  i2cList.trim();
  line("INFO", "I2C devices: " + (i2cList.length() ? i2cList : String("none")));

  mcpOk = false;
  uint8_t r1 = 0, r2 = 0;
  if (mcpWrite(R_IOCON, 0x00)) {
    olatA = 0;
    olatB = (1 << MCPB_LCD_RES);                  // screens out of reset, motor drivers in standby
    mcpWrite(R_OLATA, olatA);
    mcpWrite(R_OLATB, olatB);
    mcpWrite(R_IODIRA, 0x00);                       // GPA: all outputs (motor directions)
    mcpWrite(R_IODIRB, 0xFC);                       // GPB0/1 outputs, GPB2..7 inputs
    mcpOk = mcpRead(R_IODIRB, r1) && mcpRead(R_OLATB, r2) && r1 == 0xFC && r2 == olatB;
  }
  line(mcpOk ? "PASS" : "FAIL", mcpOk ? String("MCP23017 at 0x20 answers and keeps its settings")
                                      : String("MCP23017 at 0x20 not working: check it's seated the right way round "
                                               "(notch), its 3V3/GND, and that A0-A2 and RESET are wired"));
  line("INFO", buttons ? "Button board found (0x21-0x27)" : "No button board (fine, it's optional)");
  pinMode(PIN_BTN_INT, INPUT_PULLUP);
  line("INFO", String("Button INT line (GPIO39) is ") + (digitalRead(PIN_BTN_INT) ? "high (idle)" : "LOW (something is pulling it)"));
}

static void checkLeds() {
  strip.begin();
  strip.setBrightness(40);
  const uint32_t cols[] = {0xFF0000, 0x00FF00, 0x0000FF, 0xFFFFFF, 0};
  for (uint32_t c : cols) {
    for (int p = 0; p < LED_COUNT; p++) strip.setPixelColor(p, c);
    strip.show();
    delay(300);
  }
}

// Wiring check for the main screen cable: switches one line at a time slowly (1 s high, 1 s low),
// so a meter on the screen's pin shows it changing between 0 V and 3.3 V.
static void pinCheck() {
  struct Line { const char *pin; const char *wire; int gpio; };   // gpio -1 = RESET, which is on the I/O chip
  const Line lines[] = {{"SCK", "white", PIN_SPI_SCK}, {"SDI(MOSI)", "yellow", PIN_SPI_MOSI}, {"RESET", "orange", -1},
                        {"DC", "green", PIN_LCD_DC}, {"CS", "blue", PIN_CS_MAIN}};
  Serial.println("\nWiring check. Black probe on the screen's GND pin. Each line below switches between");
  Serial.println("0 V and 3.3 V every second for 10 seconds; a line that stays put has a wiring fault.");
  spi.end();
  for (const Line &l : lines) {
    Serial.printf("  now: red probe on the screen's %s pin (%s wire)\n", l.pin, l.wire);
    if (l.gpio >= 0) pinMode(l.gpio, OUTPUT);
    else if (!mcpOk) { Serial.println("    (skipped: the I/O chip isn't answering)"); continue; }
    for (int k = 0; k < 10; k++) {
      bool high = k & 1;
      if (l.gpio >= 0) digitalWrite(l.gpio, high); else setLcdReset(!high);
      delay(1000);
    }
    if (l.gpio >= 0) digitalWrite(l.gpio, HIGH); else setLcdReset(false);
  }
  Serial.println("  Done. Restarting the screens.");
  spi.begin(PIN_SPI_SCK, -1, PIN_SPI_MOSI, -1);
  initScreens(); screensPattern(); delay(2000); liveFrames();
}

static void help() {
  Serial.println(
      "\nCommands (type, then Enter):\n"
      "  r   run the checks again (chip, I2C, I/O chip)\n"
      "  m   motor test, all faders (needs 12 V)   1-4  one fader\n"
      "  x   stop motors (standby)\n"
      "  w   stream fader + encoder readings on/off\n"
      "  s   screen colour pattern (press any key to go back)\n"
      "  i   small screens: toggle colour inversion\n"
      "  I   main screen: toggle colour inversion\n"
      "  M   main screen type: ILI9341 240x320 <-> ST7796 320x480\n"
      "  S   main screen SPI speed 40 / 20 / 10 MHz (long wires may need slower)\n"
      "  p   main screen wiring check (switches each wire slowly, for a meter)\n"
      "  c   main screen: swap red/blue (ST7796)\n"
      "  o   main screen: rotate\n"
      "  b   backlight 25 / 50 / 100 %\n"
      "  l   LED strip: red, green, blue, white\n"
      "  h   this list");
}

static void summary() {
  Serial.println("\nBy eye:");
  Serial.println("  - Each 0.96\" screen: its own colour (1 red, 2 green, 3 blue, 4 yellow), its number, a white edge all round.");
  Serial.println("  - Main screen: RED / GREEN / BLUE bars in those colours, white edge all round.");
  Serial.println("    Wrong colours: 'I' (inversion) or 'c' (red/blue).");
  Serial.println("    Blank or garbled: 'M' switches between the 2.8/3.2\" ILI9341 (240x320) and the 3.5\" ST7796 (320x480).");
  Serial.println("  - Move each fader end to end: its bar follows and the reading goes ~0 to ~4095.");
  Serial.println("  - Turn the encoder both ways and press it.");
  Serial.println("Then 'm' for the motor test (12 V connected).");
}

// ======================================================================================
// setup / loop
// ======================================================================================
void setup() {
  Serial.begin(115200);
  uint32_t t0 = millis();
  while (!Serial && millis() - t0 < 3000) delay(10);

  for (int i = 0; i < NF; i++) {           // motors off before anything else
    ledcAttach(PIN_PWM[i], 20000, 8);
    ledcWrite(PIN_PWM[i], 0);
  }
  analogReadResolution(12);
  for (int i = 0; i < NF; i++) {
    analogSetPinAttenuation(PIN_WIPER[i], ADC_11db);
    wiperMin[i] = 4095; wiperMax[i] = 0; wiperShown[i] = -1000;
  }
  pinMode(PIN_ENC_A, INPUT_PULLUP);
  pinMode(PIN_ENC_B, INPUT_PULLUP);
  pinMode(PIN_ENC_SW, INPUT_PULLUP);
  encState = (digitalRead(PIN_ENC_A) << 1) | digitalRead(PIN_ENC_B);
  attachInterrupt(PIN_ENC_A, encIsr, CHANGE);
  attachInterrupt(PIN_ENC_B, encIsr, CHANGE);

  checkChip();
  checkI2C();
  initScreens();
  line("CHECK", "Screens initialised - check them by eye (see below)");
  screensPattern();
  checkLeds();
  delay(2500);
  liveFrames();
  summary();
  help();
}

static void runCommand(char c) {
  switch (c) {
    case 'h': help(); break;
    case 'r': checkChip(); checkI2C(); liveFrames(); break;
    case 'm': motorTest(-1); break;
    case '1': case '2': case '3': case '4': motorTest(c - '1'); break;
    case 'x': if (mcpOk) stopAll(); Serial.println("Motors stopped."); break;
    case 'w': streamWipers = !streamWipers; break;
    case 's':
      screensPattern();
      Serial.println("Showing the colour pattern. Any key to go back.");
      while (!Serial.available()) delay(20);
      while (Serial.available()) Serial.read();
      liveFrames();
      break;
    case 'i': smallInvert = !smallInvert; initScreens(); screensPattern(); delay(2000); liveFrames();
      Serial.printf("Small screens inversion %s\n", smallInvert ? "on" : "off"); break;
    case 'I': mainInvert = !mainInvert; mainLcd->invertDisplay(mainInvert); mainPattern(); delay(2000); liveFrames();
      Serial.printf("Main screen inversion %s\n", mainInvert ? "on" : "off"); break;
    case 'c':
      if (!mainIsSt7796) { Serial.println("'c' is for the ST7796 only (type M to switch screen type)."); break; }
      mainBgr = !mainBgr; st7796->bgr = mainBgr; st7796->setRotation(mainRotation); mainPattern(); delay(2000); liveFrames();
      Serial.printf("Main screen colour order %s\n", mainBgr ? "BGR" : "RGB"); break;
    case 'p': pinCheck(); break;
    case 'S':
      mainSpeed = mainSpeed > 20000000 ? 20000000 : mainSpeed > 10000000 ? 10000000 : 40000000;
      initScreens(); screensPattern(); delay(2000); liveFrames();
      Serial.printf("Main screen SPI speed %lu MHz\n", (unsigned long)(mainSpeed / 1000000)); break;
    case 'M':
      mainIsSt7796 = !mainIsSt7796;
      mainInvert = mainIsSt7796;               // IPS ST7796 usually inverted, TN ILI9341 not
      initScreens(); screensPattern(); delay(2000); liveFrames();
      Serial.printf("Main screen driver: %s\n", mainIsSt7796 ? "ST7796 3.5\" 320x480" : "ILI9341 240x320"); break;
    case 'o': mainRotation = (mainRotation + 1) & 3; mainLcd->setRotation(mainRotation); mainPattern(); delay(2000); liveFrames();
      Serial.printf("Main screen rotation %d\n", mainRotation); break;
    case 'b': backlight = backlight > 200 ? 64 : backlight > 100 ? 255 : 128; ledcWrite(PIN_LCD_BLK, backlight);
      Serial.printf("Backlight %d/255\n", backlight); break;
    case 'l': checkLeds(); Serial.println("LEDs: red, green, blue, white, off (needs the 5 V regulator)."); break;
    default: break;
  }
}

void loop() {
  static uint32_t lastUpdate = 0, swDownAt = 0;
  static bool swWasDown = false, longDone = false;

  while (Serial.available()) {
    char c = Serial.read();
    if (c > ' ') runCommand(c);
  }

  // encoder button: click = motor test, hold 1 s = screen colour pattern
  bool down = digitalRead(PIN_ENC_SW) == LOW;
  if (down && !swWasDown) { swDownAt = millis(); longDone = false; }
  if (down && !longDone && millis() - swDownAt > 1000) {
    longDone = true;
    screensPattern();
    delay(3000);
    liveFrames();
  }
  if (!down && swWasDown && !longDone && millis() - swDownAt > 30) motorTest(-1);
  swWasDown = down;

  if (millis() - lastUpdate > 100) {
    lastUpdate = millis();
    liveUpdate();
  }
}
