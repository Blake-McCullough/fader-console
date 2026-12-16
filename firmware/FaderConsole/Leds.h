// WS2812 RGB LED strip (optional). LEDs are split evenly between the 4 faders.
#pragma once
#include <Arduino.h>

namespace Leds {
void begin();
void setFader(int idx, uint32_t rgb);   // 0xRRGGBB, applied to that fader's share of the strip
void setAll(uint32_t rgb);
void show();                            // call from loop(); only sends when something changed
void reconfigure();                     // settings.ledCount / ledBrightness changed
}
