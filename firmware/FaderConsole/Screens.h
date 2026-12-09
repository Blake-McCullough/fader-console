// The 4 fader screens (0.96" ST7735 80x160) and the main screen (3.2" ILI9341 240x320, upright).
// Everything is drawn into off-screen canvases (in PSRAM) and pushed when changed, so nothing flickers.
#pragma once
#include <Arduino.h>
#include <Adafruit_GFX.h>
#include "Config.h"

namespace Screens {

constexpr int MAIN = NUM_FADERS;          // index of the main screen
constexpr int FW = 80, FH = 160;          // fader screen size (upright)
constexpr int MW = 240, MH = 320;         // main screen size (portrait)

void begin();
GFXcanvas16 &canvas(int screen);          // 0..3 fader screens, MAIN = main screen
void markDirty(int screen);
void markAllDirty();
void flush();                             // pushes changed screens, a bit at a time (call from loop)
void pushNow(int screen);                 // push one screen immediately (progress screens)
void setBacklight(uint8_t level);
void applyMainOptions();                  // settings.mainFlip / mainInvert changed: apply and redraw

}  // namespace Screens

// RGB888 -> RGB565
constexpr uint16_t rgb565(uint32_t rgb) {
  return (uint16_t)(((rgb >> 8) & 0xF800) | ((rgb >> 5) & 0x07E0) | ((rgb >> 3) & 0x001F));
}
