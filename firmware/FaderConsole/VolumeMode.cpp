#include "VolumeMode.h"
#include "MotorFaders.h"
#include "PcLink.h"
#include "Icons.h"
#include "Leds.h"
#include "Screens.h"
#include <mbedtls/base64.h>

VolumeMode volumeMode;

static const uint32_t DEFAULT_COLOURS[NUM_FADERS] = {0x3DA5FF, 0x46C46E, 0xF5A623, 0xB27CFF};

static uint32_t scale(uint32_t rgb, int pct) {
  uint32_t r = ((rgb >> 16) & 0xFF) * pct / 100, g = ((rgb >> 8) & 0xFF) * pct / 100, b = (rgb & 0xFF) * pct / 100;
  return (r << 16) | (g << 8) | b;
}

void VolumeMode::begin() {
  for (int i = 0; i < NUM_FADERS; i++) ch[i].colour = DEFAULT_COLOURS[i];
}

void VolumeMode::enter() {
  for (int i = 0; i < NUM_FADERS; i++) follow(i);
  redraw();
}

bool VolumeMode::idle() { return millis() - lastActivity > 120000; }

void VolumeMode::follow(int i) {
  if (!active || !ch[i].assigned || ch[i].idle) return;
  if (MotorFaders::msSinceHandMove(i) < 1200) return;          // you're moving it: don't fight
  if (abs(MotorFaders::position(i) - ch[i].vol) > 1 || MotorFaders::isBusy(i)) MotorFaders::moveTo(i, ch[i].vol);
}

// ------------------------------- messages from the PC --------------------------------
// see docs/protocol.md
void VolumeMode::onPcLine(const String &line) {
  int sp = line.indexOf(' ');
  String cmd = sp < 0 ? line : line.substring(0, sp);
  String args = sp < 0 ? String() : line.substring(sp + 1);

  if (cmd == "HELLO") {
    lostLink = false;
    PcLink::send(String("HELLO FaderConsole ") + FW_VERSION + " " + NUM_FADERS);
    PcLink::send(String("MODE ") + (active ? "pc" : "home"));
    asked = "";
    masterKnown = false;
    clearNowPlaying();
    return;
  }
  if (cmd == "PING") { PcLink::send("PONG"); return; }
  if (cmd == "ICON") { handleIcon(args); return; }
  if (cmd == "NOW") {                                           // NOW <title>|<artist>, or nothing: not playing
    int bar = args.indexOf('|');
    npTitle = bar < 0 ? args : args.substring(0, bar);
    npArtist = bar < 0 ? String() : args.substring(bar + 1);
    if (active) drawMainScreen();
    return;
  }
  if (cmd == "NOWART") {                                        // NOWART <w> <h> <base64>, or nothing: no cover
    handleNowArt(args);
    if (active) drawMainScreen();
    return;
  }
  if (cmd == "MASTER") {                                        // MASTER <0-100> <mute 0|1>, or "-" to stop
    int vol = 0, mute = 0;
    if (!args.length() || args[0] == '-') {
      masterKnown = false;
      if (active) drawMainScreen();
    } else if (sscanf(args.c_str(), "%d %d", &vol, &mute) >= 1) {
      masterKnown = true;
      masterVol = constrain(vol, 0, 100);
      masterMuted = mute != 0;
      if (active) drawMainScreen();
    }
    return;
  }
  if (cmd == "PAGE") {
    int bar = args.indexOf('|');
    pageTitle = bar < 0 ? args : args.substring(0, bar);
    pageSub = bar < 0 ? String() : args.substring(bar + 1);
    if (active) drawMainScreen();
    return;
  }

  int n = args.toInt() - 1;                                     // channel commands: "<n> ..."
  if (n < 0 || n >= NUM_FADERS) return;
  String rest = args.indexOf(' ') < 0 ? String() : args.substring(args.indexOf(' ') + 1);
  Ch &c = ch[n];

  if (cmd == "CH") {                                            // CH n icon vol|- mute name...
    char icon[32] = "", vol[8] = "";
    int mute = 0, used = 0;
    if (sscanf(rest.c_str(), "%31s %7s %d %n", icon, vol, &mute, &used) >= 3) {
      String newIcon = strcmp(icon, "-") == 0 ? String() : String(icon);
      String newName = rest.substring(used);
      if (newIcon != c.iconId || newName != c.name) c.hasArt = false;   // something else now: old cover goes
      c.assigned = true;
      c.iconId = newIcon;
      c.idle = strcmp(vol, "-") == 0;                           // idle: the fader stays where it is
      if (!c.idle) c.vol = constrain(atoi(vol), 0, 100);
      c.muted = mute != 0;
      c.name = newName;
      c.note = "";
      if (c.iconId.length() && !Icons::has(c.iconId) && asked.indexOf("," + c.iconId + ",") < 0) {
        asked += "," + c.iconId + ",";
        PcLink::send("NEEDICON " + c.iconId);
      }
      follow(n);
      if (active) drawFader(n);
    }
  } else if (cmd == "ART") {
    handleArt(n, rest);
  } else if (cmd == "NOTE") {
    c.note = rest;
    if (active) drawFader(n);
  } else if (cmd == "CLR") {
    c.assigned = false;
    c.idle = false;
    c.name = "";
    c.note = "";
    c.hasArt = false;
    if (active) drawFader(n);
  } else if (cmd == "VOL") {
    c.idle = false;
    c.vol = constrain(rest.toInt(), 0, 100);
    follow(n);
    if (active) drawFader(n);
  } else if (cmd == "MUTE") {
    c.muted = rest.toInt() != 0;
    if (active) drawFader(n);
  } else if (cmd == "COLOR") {
    c.colour = strtoul(rest.c_str(), nullptr, 16) & 0xFFFFFF;
    if (active) drawFader(n);
  }
}

// ICON id 64 64 <base64 RGB565 little-endian>
void VolumeMode::handleIcon(const String &args) {
  char id[32];
  int w = 0, h = 0, used = 0;
  if (sscanf(args.c_str(), "%31s %d %d %n", id, &w, &h, &used) < 3) return;
  const char *b64 = args.c_str() + used;
  size_t inLen = strlen(b64), outLen = 0;
  size_t cap = (size_t)w * h * 2 + 4;
  uint8_t *buf = (uint8_t *)ps_malloc(cap);
  if (!buf) return;
  if (mbedtls_base64_decode(buf, cap, &outLen, (const unsigned char *)b64, inLen) == 0 && Icons::store(id, w, h, buf, outLen)) {
    for (int i = 0; i < NUM_FADERS; i++) if (active && ch[i].iconId == id) drawFader(i);
  }
  free(buf);
}

// ART n 64 64 <base64 RGB565 little-endian>: a picture for this fader instead of the icon (e.g. the
// song's cover). Kept in RAM only. "ART n" alone clears it.
void VolumeMode::handleArt(int n, const String &args) {
  Ch &c = ch[n];
  int w = 0, h = 0, used = 0;
  if (sscanf(args.c_str(), "%d %d %n", &w, &h, &used) < 2 || w != Icons::SIZE || h != Icons::SIZE) {
    c.hasArt = false;
    if (active) drawFader(n);
    return;
  }
  const size_t need = (size_t)w * h * 2;
  if (!c.art) c.art = (uint16_t *)ps_malloc(need + 4);
  if (!c.art) return;
  const char *b64 = args.c_str() + used;
  size_t outLen = 0;
  c.hasArt = mbedtls_base64_decode((uint8_t *)c.art, need + 4, &outLen, (const unsigned char *)b64, strlen(b64)) == 0 && outLen == need;
  if (active) drawFader(n);
}

void VolumeMode::handleNowArt(const String &args) {
  int w = 0, h = 0, used = 0;
  npSize = 0;
  if (sscanf(args.c_str(), "%d %d %n", &w, &h, &used) < 2 || w != h || w < 16 || w > 128) return;
  const size_t need = (size_t)w * h * 2;
  if (!npArt) npArt = (uint16_t *)ps_malloc(128 * 128 * 2 + 4);
  if (!npArt) return;
  const char *b64 = args.c_str() + used;
  size_t outLen = 0;
  if (mbedtls_base64_decode((uint8_t *)npArt, 128 * 128 * 2 + 4, &outLen, (const unsigned char *)b64, strlen(b64)) == 0 && outLen == need)
    npSize = w;
}

void VolumeMode::clearNowPlaying() {
  npTitle = "";
  npArtist = "";
  npSize = 0;
}

// ------------------------------- what you do on the console ----------------------------
void VolumeMode::onHandMove(int i, int pct) {
  lastActivity = millis();
  if (!ch[i].assigned || ch[i].idle) return;                   // nothing to control: just a fader
  ch[i].vol = pct;
  ch[i].pendingSend = pct;
  drawFader(i);
}

void VolumeMode::onTurn(int d) { lastActivity = millis(); PcLink::send("ENC " + String(d)); }
void VolumeMode::onPressTurn(int d) { lastActivity = millis(); PcLink::send("ENCP " + String(d)); }
void VolumeMode::onClick() { lastActivity = millis(); PcLink::send("ENCBTN"); }
void VolumeMode::onButton(int b, bool down) { lastActivity = millis(); PcLink::send("BTN " + String(b + 1) + " " + (down ? 1 : 0)); }

void VolumeMode::loop() {
  // send fader moves to the PC, at most ~25 per second per fader
  for (int i = 0; i < NUM_FADERS; i++) {
    Ch &c = ch[i];
    if (c.pendingSend >= 0 && millis() - c.lastSend >= 40) {
      PcLink::send("FADER " + String(i + 1) + " " + String(c.pendingSend));
      c.pendingSend = -1;
      c.lastSend = millis();
    }
  }
  bool conn = PcLink::connected();
  if (conn != wasConnected) {
    wasConnected = conn;
    if (!conn) {                                                       // PC app gone: clear the channels
      for (auto &c : ch) { c.assigned = false; c.idle = false; c.hasArt = false; }
      masterKnown = false;
      clearNowPlaying();
      lostLink = true;
    } else if (lostLink) {
      // the PC was silent long enough for the channels to be cleared, then came back without
      // saying hello (a stall, not a new connection): say hello so it sends everything again
      lostLink = false;
      PcLink::send(String("HELLO FaderConsole ") + FW_VERSION + " " + NUM_FADERS);
    }
    if (active) redraw();
  }
  static uint32_t lastMain = 0;
  if (active && millis() - lastMain > 1000) { lastMain = millis(); drawMainScreen(); }
}

// ------------------------------- drawing ------------------------------------------------
void VolumeMode::drawFader(int i) {
  Ch &c = ch[i];
  Ui::Channel v;
  v.empty = !c.assigned;
  v.name = c.name;
  v.iconId = c.iconId;
  v.art = c.hasArt ? c.art : nullptr;
  v.glyph = c.name.equalsIgnoreCase("master") || c.name.equalsIgnoreCase("system") ? Ui::Glyph::Speaker : Ui::Glyph::Letter;
  v.pct = c.vol;
  v.muted = c.muted;
  v.idle = c.idle;
  v.note = c.note;
  v.accent = c.colour;
  if (!PcLink::connected() && i == 0) { v.empty = false; v.name = "No PC"; v.glyph = Ui::Glyph::Speaker; v.muted = true; v.idle = false; v.note = "start the app"; }
  Ui::drawChannel(i, v);
  uint32_t led = !c.assigned ? 0 : c.idle ? 0x080808 : c.muted ? 0x400000 : scale(c.colour, 10 + c.vol * 9 / 10);
  Leds::setFader(i, led);
}

void VolumeMode::drawMainScreen() {
  String info;
  if (!PcLink::connected()) info = "Waiting for the PC app";
  else info = PcLink::usbActive() ? "Connected by USB" : "Connected by Bluetooth";
  Ui::NowPlaying np;
  np.title = npTitle;
  np.artist = npArtist;
  if (npSize) { np.art = npArt; np.size = npSize; }
  if (PcLink::connected() && masterKnown) {
    Ui::drawMaster(title(), masterVol, masterMuted, pageTitle, pageSub, info, consoleStatus(), &np);
    return;
  }
  if (PcLink::connected() && npTitle.length()) info = npArtist.length() ? npTitle + " - " + npArtist : npTitle;
  Ui::drawMain(title(), PcLink::connected() ? pageTitle : String("PC Volume"), PcLink::connected() ? pageSub : String(""), info, consoleStatus());
}

void VolumeMode::redraw() {
  for (int i = 0; i < NUM_FADERS; i++) drawFader(i);
  drawMainScreen();
}
