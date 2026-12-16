#include "Leds.h"
#include "Config.h"
#include "Settings.h"
#include <Adafruit_NeoPixel.h>

namespace Leds {

static Adafruit_NeoPixel *strip = nullptr;
static uint32_t faderColour[NUM_FADERS] = {0};
static bool dirty = true;
static uint32_t lastShow = 0;

void begin() {
  if (settings.ledCount == 0) return;
  strip = new Adafruit_NeoPixel(settings.ledCount, PIN_LED_DATA, NEO_GRB + NEO_KHZ800);
  strip->begin();
  strip->setBrightness(settings.ledBrightness);
  strip->clear();
  strip->show();
}

void reconfigure() {
  if (strip) {
    strip->clear();
    strip->show();
    delete strip;
    strip = nullptr;
  }
  begin();
  dirty = true;
}

void setFader(int idx, uint32_t rgb) {
  if (idx < 0 || idx >= NUM_FADERS || faderColour[idx] == rgb) return;
  faderColour[idx] = rgb;
  dirty = true;
}

void setAll(uint32_t rgb) { for (int i = 0; i < NUM_FADERS; i++) setFader(i, rgb); }

void show() {
  if (!strip || !dirty || millis() - lastShow < 20) return;
  int n = strip->numPixels();
  for (int p = 0; p < n; p++) {
    int idx = min(NUM_FADERS - 1, p * NUM_FADERS / max(1, n));
    strip->setPixelColor(p, faderColour[idx]);
  }
  strip->show();
  dirty = false;
  lastShow = millis();
}

}  // namespace Leds
