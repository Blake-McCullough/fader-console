// Smart home mode: each Home Assistant area is a page; each fader dims one light in it.
//   turn the encoder   -> next / previous area (big areas span several pages)
//   click the encoder  -> whole area on / off
//   buttons 1-4        -> toggle the light on that fader
// Faders follow changes made anywhere else (phone, voice, automations).
#pragma once
#include "Mode.h"
#include "Ui.h"
#include "Config.h"
#include <vector>

class SmartHomeMode : public Mode {
 public:
  const char *title() override { return "SMART HOME"; }
  void begin() override;
  void enter() override;
  void loop() override;
  void onHandMove(int fader, int pct) override;
  void onTurn(int detents) override;
  void onClick() override;
  void onButton(int button, bool down) override;
  void redraw() override;
  bool idle() override;

 private:
  struct Page { int area; int first; };         // first light index within the area
  std::vector<Page> pages;
  int page = 0;
  uint32_t seenStructure = 0, seenState = 0;
  int pendingPct[NUM_FADERS] = {-1, -1, -1, -1};
  uint32_t lastSend[NUM_FADERS] = {0};
  uint32_t lastActivity = 0;
  String currentAreaId;

  void buildPages();
  int lightAt(int fader);                       // HomeAssistant light index or -1
  void syncFaders();
  void drawFader(int i);
  void drawMainScreen();
};

extern SmartHomeMode smartHomeMode;
