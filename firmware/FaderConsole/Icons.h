// App icons sent by the PC (64x64 RGB565). Saved in flash so each icon is only sent once.
#pragma once
#include <Arduino.h>
#include <Adafruit_GFX.h>

namespace Icons {
constexpr int SIZE = 64;
void begin();
bool has(const String &id);
bool store(const String &id, int w, int h, const uint8_t *rgb565le, size_t len);
bool draw(GFXcanvas16 &c, const String &id, int x, int y);   // false if we don't have it
void clearAll();
}
