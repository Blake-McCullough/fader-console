#include "PcSettings.h"
#include "PcLink.h"
#include "Settings.h"
#include "Screens.h"
#include "Leds.h"
#include "Net.h"
#include "HomeAssistant.h"
#include "MotorFaders.h"
#include "OtaUpdate.h"
#include <WiFi.h>
#include <esp_system.h>
#include <esp_heap_caps.h>

namespace PcSettings {

static uint32_t restartAt = 0;
static bool preview = false;
static uint32_t sentPushes[NUM_FADERS + 1];
static uint32_t lastScreenSend[NUM_FADERS + 1];
static uint32_t lastAnySend = 0;
static bool updateWanted = false;              // UPDATE: check (and install) on the next loop
static uint32_t wifiChangedAt = 0;             // Wi-Fi details changed: reconnect a moment later

// ------------------------------- settings ---------------------------------------------

static String value(const String &key) {
  if (key == "backlight") return String(settings.backlight);
  if (key == "mainScreen") return String(settings.mainScreen);
  if (key == "mainInvert") return String(settings.mainInvert ? 1 : 0);
  if (key == "mainFlip") return String(settings.mainFlip ? 1 : 0);
  if (key == "faderInvert") return String(settings.screenInvert ? 1 : 0);
  if (key == "ledCount") return String(settings.ledCount);
  if (key == "ledBrightness") return String(settings.ledBrightness);
  if (key == "encSteps") return String(settings.encStepsPerDetent);
  if (key == "bluetooth") return String(settings.bleEnabled ? 1 : 0);
  if (key == "autoUpdate") return String(settings.autoUpdate ? 1 : 0);
  if (key == "haUrl") return settings.haUrl;
  if (key == "haToken") return settings.haToken.length() ? "1" : "0";     // never sent back, only whether it's set
  if (key == "hiddenAreas") return settings.hiddenAreas;
  if (key == "faderReverse") return String(settings.faderReverse);
  if (key == "encReverse") return settings.encReverse ? "1" : "0";
  if (key == "wifiSsid") return settings.wifiSsid;
  if (key == "wifiPass") return settings.wifiPass.length() ? "1" : "0";   // never sent back either
  return String();
}

static const char *const KEYS[] = {"backlight", "mainScreen", "mainInvert", "mainFlip", "faderInvert",
                                   "ledCount", "ledBrightness", "encSteps", "bluetooth", "autoUpdate",
                                   "haUrl", "haToken", "hiddenAreas", "faderReverse", "encReverse", "wifiSsid", "wifiPass"};

static void sendValue(const String &key) { PcLink::send("SET " + key + " " + value(key)); }

// Why the console last started, in words (the PC app logs it: a crash or a power dip shows up there).
static const char *resetReason() {
  switch (esp_reset_reason()) {
    case ESP_RST_POWERON: return "power on";
    case ESP_RST_EXT: return "reset button";
    case ESP_RST_SW: return "restarted itself";
    case ESP_RST_PANIC: return "crash";
    case ESP_RST_INT_WDT: return "interrupt watchdog";
    case ESP_RST_TASK_WDT: return "task watchdog";
    case ESP_RST_WDT: return "watchdog";
    case ESP_RST_DEEPSLEEP: return "deep sleep";
    case ESP_RST_BROWNOUT: return "power dip (brownout)";
    case ESP_RST_SDIO: return "SDIO";
    case ESP_RST_USB: return "USB";
    case ESP_RST_JTAG: return "JTAG";
    default: return "unknown";
  }
}

static void sendInfo() {
  PcLink::send("INFO wifi " + (Net::wifiConnected() ? WiFi.SSID() : String("-")));
  PcLink::send("INFO ip " + (Net::wifiConnected() ? Net::ip() : String("-")));
  String h = !ha.configured() ? "off" : ha.online() ? "online" : "offline";
  PcLink::send("INFO ha " + h);
  PcLink::send("INFO main " + String(Screens::MW) + "x" + String(Screens::MH));
  PcLink::send("INFO update " + OtaUpdate::status());
  PcLink::send(String("INFO reset ") + resetReason());
  PcLink::send("INFO temp " + String(temperatureRead(), 0));   // the chip's own sensor, degrees C
  PcLink::send("INFO uptime " + String(millis() / 1000));
  PcLink::send("INFO ble " + String(PcLink::bleLost()) + " bytes lost");
  // memory left: internal RAM (Wi-Fi, Bluetooth and TLS need it) and the largest piece of it
  PcLink::send("INFO heap " + String(heap_caps_get_free_size(MALLOC_CAP_INTERNAL) / 1024) + " KB free, " +
               String(heap_caps_get_largest_free_block(MALLOC_CAP_INTERNAL) / 1024) + " KB largest, " +
               String(heap_caps_get_free_size(MALLOC_CAP_SPIRAM) / 1024) + " KB PSRAM");
}

static bool flag(const String &v) { return v.toInt() != 0; }

static void set(const String &key, String v) {
  v.trim();
  bool known = true;
  if (key == "backlight") {
    settings.backlight = constrain(v.toInt(), 10, 255);
    Screens::setBacklight(settings.backlight);
  } else if (key == "mainScreen") {
    uint8_t t = constrain(v.toInt(), 0, 1);
    if (t != settings.mainScreen) {
      settings.mainScreen = t;
      settings.mainInvert = t == 1;                 // the usual colour setting for that screen
      restartAt = millis() + 800;                   // a different driver and canvas size: start again
    }
  } else if (key == "mainInvert" || key == "mainFlip") {
    (key == "mainInvert" ? settings.mainInvert : settings.mainFlip) = flag(v);
    Screens::applyMainOptions();
  } else if (key == "faderInvert") {
    settings.screenInvert = flag(v);
    Screens::applyFaderOptions();
  } else if (key == "ledCount" || key == "ledBrightness") {
    if (key == "ledCount") settings.ledCount = constrain(v.toInt(), 0, 200);
    else settings.ledBrightness = constrain(v.toInt(), 0, 255);
    Leds::reconfigure();
  } else if (key == "encSteps") {
    settings.encStepsPerDetent = constrain(v.toInt(), 1, 8);
  } else if (key == "bluetooth") {
    settings.save();
    sendValue(key);                                 // answer before a Bluetooth link drops
    PcLink::setBleEnabled(flag(v));
    return;
  } else if (key == "autoUpdate") {
    settings.autoUpdate = flag(v);
  } else if (key == "haUrl" || key == "haToken") {
    if (key == "haUrl") settings.haUrl = v;
    else settings.haToken = v == "-" ? String() : v;  // "-" clears it
    ha.reconfigure();
  } else if (key == "hiddenAreas") {
    settings.hiddenAreas = v;
    ha.refresh();
  } else if (key == "encReverse") {
    settings.encReverse = flag(v);
  } else if (key == "faderReverse") {
    settings.faderReverse = constrain(v.toInt(), 0, 15);
    MotorFaders::setReverse(settings.faderReverse);
  } else if (key == "wifiSsid" || key == "wifiPass") {
    if (key == "wifiSsid") settings.wifiSsid = v;
    else settings.wifiPass = v == "-" ? String() : v;  // "-" clears it (an open network)
    wifiChangedAt = millis() | 1;                   // both usually come together: join once, after the second
  } else {
    known = false;
  }
  if (!known) return;
  settings.save();
  sendValue(key);
  if (restartAt) PcLink::send("RESTART");
}

// ------------------------------- screen previews --------------------------------------
// SCR <n> <w> <h> <base64>: n = 0 main, 1-4 fader screens. The pixels are RGB565 (little-endian),
// run-length coded: a byte h, then h < 128: h+1 pixels as they are, h >= 128: one pixel repeated (h & 127) + 2 times.

static const char B64[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

static size_t rle(const uint16_t *px, size_t n, uint8_t *out) {
  size_t o = 0, i = 0;
  while (i < n) {
    size_t run = 1;
    while (i + run < n && run < 129 && px[i + run] == px[i]) run++;
    if (run >= 3) {
      out[o++] = 0x80 | (run - 2);                     // run is 3..129
      out[o++] = px[i] & 0xFF;
      out[o++] = px[i] >> 8;
      i += run;
      continue;
    }
    size_t start = i, lit = 0;                         // literal run: until 3 equal pixels in a row, max 128
    while (i < n && lit < 128) {
      if (i + 2 < n && px[i] == px[i + 1] && px[i] == px[i + 2]) break;
      i++;
      lit++;
    }
    out[o++] = lit - 1;
    for (size_t k = start; k < start + lit; k++) { out[o++] = px[k] & 0xFF; out[o++] = px[k] >> 8; }
  }
  return o;
}

static void sendScreen(int screen) {
  GFXcanvas16 &c = Screens::canvas(screen);
  const uint16_t *px = c.getBuffer();
  if (!px) return;
  size_t n = (size_t)c.width() * c.height();
  uint8_t *buf = (uint8_t *)ps_malloc(n * 2 + n / 128 + 16);
  if (!buf) return;
  size_t len = rle(px, n, buf);

  int num = screen == Screens::MAIN ? 0 : screen + 1;
  String head = "SCR " + String(num) + " " + String(c.width()) + " " + String(c.height()) + " ";
  PcLink::sendRaw(head.c_str(), head.length());
  char chunk[1024];                                    // base64, 768 bytes in -> 1024 characters out
  size_t ci = 0;
  for (size_t i = 0; i < len; i += 3) {
    uint32_t v = (uint32_t)buf[i] << 16;
    if (i + 1 < len) v |= (uint32_t)buf[i + 1] << 8;
    if (i + 2 < len) v |= buf[i + 2];
    chunk[ci++] = B64[(v >> 18) & 63];
    chunk[ci++] = B64[(v >> 12) & 63];
    chunk[ci++] = i + 1 < len ? B64[(v >> 6) & 63] : '=';
    chunk[ci++] = i + 2 < len ? B64[v & 63] : '=';
    if (ci == sizeof chunk) { PcLink::sendRaw(chunk, ci); ci = 0; }
  }
  chunk[ci++] = '\n';
  PcLink::sendRaw(chunk, ci);
  free(buf);
}

static void previewLoop() {
  if (!preview) return;
  if (!PcLink::connected() || !PcLink::onUsb()) { preview = false; return; }
  uint32_t now = millis();
  if (now - lastAnySend < 50) return;
  for (int s = 0; s <= Screens::MAIN; s++) {
    uint32_t p = Screens::pushCount(s);
    uint32_t gap = s == Screens::MAIN ? 300 : 120;     // at most ~3 / ~8 frames a second
    if (p == sentPushes[s] || now - lastScreenSend[s] < gap) continue;
    sentPushes[s] = p;
    lastScreenSend[s] = now;
    lastAnySend = now;
    sendScreen(s);
    return;                                            // one screen per loop, so the console stays responsive
  }
}

// ------------------------------- messages ---------------------------------------------

bool handle(const String &line) {
  int sp = line.indexOf(' ');
  String cmd = sp < 0 ? line : line.substring(0, sp);
  String args = sp < 0 ? String() : line.substring(sp + 1);

  if (cmd == "GETSET") {
    for (const char *k : KEYS) sendValue(k);
    sendInfo();
    PcLink::send("SETEND");
    return true;
  }
  if (cmd == "SET") {
    int s2 = args.indexOf(' ');
    set(s2 < 0 ? args : args.substring(0, s2), s2 < 0 ? String() : args.substring(s2 + 1));
    return true;
  }
  if (cmd == "GETAREAS") {
    String hidden = "," + settings.hiddenAreas + ",";
    for (auto &a : ha.allAreas)
      PcLink::send("AREA " + a.id + " " + (hidden.indexOf("," + a.id + ",") >= 0 ? "1 " : "0 ") + a.name);
    PcLink::send("AREAEND");
    return true;
  }
  if (cmd == "UPDATE") {                          // check for new firmware now, and install it if there is
    updateWanted = true;
    PcLink::send("INFO update Checking for updates...");
    return true;
  }
  if (cmd == "PREVIEW") {
    preview = args.toInt() != 0 && PcLink::onUsb();
    for (int s = 0; s <= Screens::MAIN; s++) sentPushes[s] = Screens::pushCount(s) - 1;   // send every screen once
    return true;
  }
  return false;
}

void loop() {
  if (restartAt && (int32_t)(millis() - restartAt) >= 0) ESP.restart();
  if (wifiChangedAt && millis() - wifiChangedAt > 1500) {
    wifiChangedAt = 0;
    Net::reconnect();
  }
  if (updateWanted) {
    updateWanted = false;
    bool found = OtaUpdate::checkNow(true);         // installs and restarts if there's a newer one
    (void)found;
    PcLink::send("INFO update " + OtaUpdate::status());
  }
  previewLoop();
}

}  // namespace PcSettings
