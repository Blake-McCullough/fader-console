#include "Screens.h"
#include "MotorFaders.h"
#include "Settings.h"
#include <SPI.h>
#include <Adafruit_ST7735.h>
#include <Adafruit_ILI9341.h>
#include "ST7796.h"

namespace Screens {

static SPIClass spi(FSPI);
static Adafruit_ST7735 *small[NUM_FADERS];
int MW = 240, MH = 320;
static Adafruit_SPITFT *big = nullptr;     // whichever main screen driver is in use
static GFXcanvas16 *cv[NUM_FADERS + 1];
static bool dirty[NUM_FADERS + 1];
static uint32_t lastPush[NUM_FADERS + 1];
static uint32_t pushes[NUM_FADERS + 1];
static int rr = 0;

void begin() {
  // the backlight is shared; PWM lets us dim all screens
  ledcAttach(PIN_LCD_BLK, 5000, 8);
  ledcWrite(PIN_LCD_BLK, 0);

  // hold every chip-select high before talking to any of them
  for (int i = 0; i < NUM_FADERS; i++) { pinMode(PIN_CS_FADER[i], OUTPUT); digitalWrite(PIN_CS_FADER[i], HIGH); }
  pinMode(PIN_CS_MAIN, OUTPUT);
  digitalWrite(PIN_CS_MAIN, HIGH);
  spi.begin(PIN_SPI_SCK, -1, PIN_SPI_MOSI, -1);

  // one shared reset line (on the I/O chip)
  MotorFaders::setLcdReset(true);
  delay(20);
  MotorFaders::setLcdReset(false);
  delay(150);

  for (int i = 0; i < NUM_FADERS; i++) {
    small[i] = new Adafruit_ST7735(&spi, PIN_CS_FADER[i], PIN_LCD_DC, -1);
    cv[i] = new GFXcanvas16(FW, FH);
  }
  applyFaderOptions();
  // main screen: reset comes from the I/O chip, so no reset pin here
  if (settings.mainScreen == 1) {
    ST7796 *st = new ST7796(&spi, PIN_CS_MAIN, PIN_LCD_DC);
    st->begin(40000000);
    big = st;
    MW = 320; MH = 480;
  } else {
    Adafruit_ILI9341 *ili = new Adafruit_ILI9341(&spi, PIN_LCD_DC, PIN_CS_MAIN, -1);
    ili->begin(40000000);
    big = ili;
    MW = 240; MH = 320;
  }
  big->fillScreen(0);
  cv[MAIN] = new GFXcanvas16(MW, MH);
  applyMainOptions();

  for (int i = 0; i <= MAIN; i++) { cv[i]->fillScreen(0); dirty[i] = true; lastPush[i] = 0; }
  setBacklight(settings.backlight);
}

const char *mainName(uint8_t type) { return type == 1 ? "3.5\"" : "3.2\""; }

GFXcanvas16 &canvas(int screen) { return *cv[constrain(screen, 0, MAIN)]; }
void markDirty(int screen) { if (screen >= 0 && screen <= MAIN) dirty[screen] = true; }
void markAllDirty() { for (int i = 0; i <= MAIN; i++) dirty[i] = true; }
void setBacklight(uint8_t level) { ledcWrite(PIN_LCD_BLK, level); }

void applyFaderOptions() {
  for (int i = 0; i < NUM_FADERS; i++) {
    small[i]->initR(settings.screenInvert ? INITR_MINI160x80_PLUGIN : INITR_MINI160x80);
    small[i]->setSPISpeed(27000000);
    small[i]->setRotation(0);                       // upright: 80 wide x 160 tall
    small[i]->fillScreen(ST77XX_BLACK);
    dirty[i] = true;
  }
}

uint32_t pushCount(int screen) { return (screen >= 0 && screen <= MAIN) ? pushes[screen] : 0; }

void applyMainOptions() {
  if (!big) return;
  big->setRotation(settings.mainFlip ? 2 : 0);    // portrait, either way up
  big->invertDisplay(settings.mainInvert);
  dirty[MAIN] = true;
}

void flush() {
  // push at most one screen per call so the main loop stays responsive
  for (int n = 0; n <= MAIN; n++) {
    int i = (rr + n) % (MAIN + 1);
    if (!dirty[i] || millis() - lastPush[i] < 33) continue;   // ~30 fps max per screen
    dirty[i] = false;
    lastPush[i] = millis();
    if (!cv[i]->getBuffer()) continue;
    if (i == MAIN) big->drawRGBBitmap(0, 0, cv[i]->getBuffer(), MW, MH);
    else small[i]->drawRGBBitmap(0, 0, cv[i]->getBuffer(), FW, FH);
    pushes[i]++;
    rr = (i + 1) % (MAIN + 1);
    return;
  }
}

void pushNow(int i) {
  if (i < 0 || i > MAIN || !cv[i]->getBuffer()) return;
  dirty[i] = false;
  lastPush[i] = millis();
  if (i == MAIN) big->drawRGBBitmap(0, 0, cv[i]->getBuffer(), MW, MH);
  else small[i]->drawRGBBitmap(0, 0, cv[i]->getBuffer(), FW, FH);
  pushes[i]++;
}

}  // namespace Screens
