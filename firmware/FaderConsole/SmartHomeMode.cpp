#include "SmartHomeMode.h"
#include "PcLink.h"
#include "HomeAssistant.h"
#include "MotorFaders.h"
#include "Leds.h"
#include "Net.h"
#include "VolumeMode.h"   // consoleStatus()

SmartHomeMode smartHomeMode;

static uint32_t scale(uint32_t rgb, int pct) {
  uint32_t r = ((rgb >> 16) & 0xFF) * pct / 100, g = ((rgb >> 8) & 0xFF) * pct / 100, b = (rgb & 0xFF) * pct / 100;
  return (r << 16) | (g << 8) | b;
}

static int lightPct(const HaLight &l) { return l.on ? max(1, (int)lroundf(l.bri / 2.55f)) : 0; }

void SmartHomeMode::begin() { ha.begin(); }

bool SmartHomeMode::idle() { return millis() - lastActivity > 120000; }

void SmartHomeMode::buildPages() {
  pages.clear();
  int keep = 0;
  for (size_t a = 0; a < ha.areas.size(); a++)
    for (size_t f = 0; f < ha.areas[a].lights.size(); f += NUM_FADERS) {
      if (ha.areas[a].id == currentAreaId && f == 0) keep = pages.size();
      pages.push_back({(int)a, (int)f});
    }
  page = pages.empty() ? 0 : constrain(keep, 0, (int)pages.size() - 1);
}

int SmartHomeMode::lightAt(int i) {
  if (pages.empty()) return -1;
  const Page &p = pages[page];
  const HaArea &a = ha.areas[p.area];
  int k = p.first + i;
  return k < (int)a.lights.size() ? a.lights[k] : -1;
}

void SmartHomeMode::syncFaders() {
  if (!active) return;
  for (int i = 0; i < NUM_FADERS; i++) {
    int li = lightAt(i);
    if (li < 0 || !ha.lights[li].known) continue;
    if (MotorFaders::msSinceHandMove(i) < 1500 || pendingPct[i] >= 0) continue;   // you're using it
    int want = lightPct(ha.lights[li]);
    if (abs(MotorFaders::position(i) - want) > 1) MotorFaders::moveTo(i, want);
  }
}

void SmartHomeMode::enter() {
  if (ha.structureVersion != seenStructure) { seenStructure = ha.structureVersion; buildPages(); }
  syncFaders();
  redraw();
}

void SmartHomeMode::loop() {
  ha.loop(active || !PcLink::connected());
  if (ha.structureVersion != seenStructure) {
    seenStructure = ha.structureVersion;
    buildPages();
    if (active) { syncFaders(); redraw(); }
  }
  if (ha.stateVersion != seenState) {
    seenState = ha.stateVersion;
    if (active) { syncFaders(); for (int i = 0; i < NUM_FADERS; i++) drawFader(i); }
  }
  // send fader moves, at most ~7 per second per light (Home Assistant and bulbs don't like more)
  for (int i = 0; i < NUM_FADERS; i++) {
    if (pendingPct[i] >= 0 && millis() - lastSend[i] > 150) {
      int li = lightAt(i);
      if (li >= 0) ha.setLevel(li, pendingPct[i]);
      pendingPct[i] = -1;
      lastSend[i] = millis();
    }
  }
  static uint32_t lastMain = 0;
  if (active && millis() - lastMain > 1000) { lastMain = millis(); drawMainScreen(); }
}

void SmartHomeMode::onHandMove(int i, int pct) {
  lastActivity = millis();
  int li = lightAt(i);
  if (li < 0) return;
  pendingPct[i] = pct;
  HaLight &l = ha.lights[li];          // show it right away
  l.on = pct > 0;
  l.bri = (uint8_t)lroundf(pct * 2.55f);
  drawFader(i);
}

void SmartHomeMode::onTurn(int d) {
  lastActivity = millis();
  if (pages.empty()) return;
  int n = pages.size();
  page = ((page + d) % n + n) % n;
  currentAreaId = ha.areas[pages[page].area].id;
  for (int i = 0; i < NUM_FADERS; i++) pendingPct[i] = -1;
  syncFaders();
  redraw();
}

void SmartHomeMode::onClick() {
  lastActivity = millis();
  if (pages.empty()) return;
  int a = pages[page].area;
  bool anyOn = false;
  for (int li : ha.areas[a].lights) anyOn |= ha.lights[li].on;
  ha.setAreaPower(a, !anyOn);
}

void SmartHomeMode::onButton(int b, bool down) {
  lastActivity = millis();
  if (!down || b >= NUM_FADERS) return;
  int li = lightAt(b);
  if (li < 0) return;
  ha.setLevel(li, ha.lights[li].on ? 0 : 100);
}

void SmartHomeMode::drawFader(int i) {
  Ui::Channel v;
  int li = lightAt(i);
  if (li >= 0) {
    const HaLight &l = ha.lights[li];
    v.empty = false;
    v.name = l.name;
    v.glyph = Ui::Glyph::Bulb;
    v.pct = lightPct(l);
    v.muted = !l.on;
    v.accent = l.rgb;
    if (!l.known) v.note = "...";
    Leds::setFader(i, l.on ? scale(l.rgb, 15 + v.pct * 85 / 100) : 0);
  } else {
    Leds::setFader(i, 0);
  }
  Ui::drawChannel(i, v);
}

void SmartHomeMode::drawMainScreen() {
  String titleText, sub, info;
  if (!ha.configured()) {
    titleText = "Set up";
    sub = "Home Assistant";
    info = Net::setupNetworkActive() ? "Join Wi-Fi \"" + Net::setupNetworkName() + "\"" : "Open http://" + Net::ip();
  } else if (!ha.ready()) {
    titleText = "Connecting";
    sub = "Home Assistant";
    info = ha.error().length() ? ha.error() : (Net::wifiConnected() ? "Please wait" : "No Wi-Fi");
  } else if (pages.empty()) {
    titleText = "No lights";
    sub = "Add lights to areas in Home Assistant";
  } else {
    const Page &p = pages[page];
    const HaArea &a = ha.areas[p.area];
    titleText = a.name;
    int pagesInArea = (a.lights.size() + NUM_FADERS - 1) / NUM_FADERS;
    sub = pagesInArea > 1 ? String(p.first / NUM_FADERS + 1) + " of " + pagesInArea : String("");
    info = String(page + 1) + " / " + String(pages.size()) + "  -  click: all on/off";
  }
  Ui::drawMain(title(), titleText, sub, info, consoleStatus());
}

void SmartHomeMode::redraw() {
  for (int i = 0; i < NUM_FADERS; i++) drawFader(i);
  drawMainScreen();
}
