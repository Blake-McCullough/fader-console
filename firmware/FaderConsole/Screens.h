// The 4 fader screens (0.96" ST7735 80x160) and the main screen, upright: either a 3.2" ILI9341 (240x320)
// or a 3.5" ST7796 (320x480), chosen by settings.mainScreen.
// Everything is drawn into off-screen canvases (in PSRAM) and pushed when changed, so nothing flickers.
#pragma once
#include <Arduino.h>
#include <Adafruit_GFX.h>
#include "Config.h"

namespace Screens {

constexpr int MAIN = NUM_FADERS;          // index of the main screen
constexpr int FW = 80, FH = 160;          // fader screen size (upright)
extern int MW, MH;                        // main screen size (portrait): 240x320 or 320x480, set by begin()
inline bool mainLarge() { return MW >= 320; }   // the 3.5" screen: Ui uses bigger fonts

void begin();
GFXcanvas16 &canvas(int screen);          // 0..3 fader screens, MAIN = main screen
void markDirty(int screen);
void markAllDirty();
void flush();                             // pushes changed screens, a bit at a time (call from loop)
void pushNow(int screen);                 // push one screen immediately (progress screens)
void setBacklight(uint8_t level);
void applyMainOptions();                  // settings.mainFlip / mainInvert changed: apply and redraw
void applyFaderOptions();                 // settings.screenInvert changed: set the fader screens up again
uint32_t pushCount(int screen);           // bumps each time that screen is sent to the display (for previews)
const char *mainName(uint8_t type);       // "3.2\"" (ILI9341 240x320) / "3.5\"" (ST7796 320x480)

}  // namespace Screens

// RGB888 -> RGB565
constexpr uint16_t rgb565(uint32_t rgb) {
  return (uint16_t)(((rgb >> 8) & 0xF800) | ((rgb >> 5) & 0x07E0) | ((rgb >> 3) & 0x001F));
}
