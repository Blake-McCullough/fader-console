// Home Assistant WebSocket API client: reads your areas and the lights in them,
// keeps live light states, and switches / dims lights.
#pragma once
#include <Arduino.h>
#include <vector>
#include <ArduinoJson.h>
#include "WsClient.h"

struct HaLight {
  String id;                 // entity id, e.g. light.kitchen
  String name;               // friendly name
  bool known = false;        // we've received its state
  bool on = false;
  uint8_t bri = 0;           // 0..255
  uint32_t rgb = 0xFFB46B;   // current colour (warm white if the light has no colour)
  bool dimmable = true;
};

struct HaArea {
  String id, name;
  std::vector<int> lights;   // indexes into HomeAssistant::lights
};

struct HaAreaName {          // every area with lights, hidden ones included (for the PC app's area list)
  String id, name;
};

class HomeAssistant {
 public:
  void begin();
  // mayConnect: (re)connecting may stall the loop for a moment, so the console only does it
  // when nothing else needs the loop (not while the PC app drives the faders)
  void loop(bool mayConnect);
  bool configured() const { return url.length() && token.length(); }
  bool online() { return ws.connected() && authed; }
  bool ready() { return online() && structureLoaded; }
  const String &error() const { return err; }

  std::vector<HaArea> areas;
  std::vector<HaLight> lights;
  std::vector<HaAreaName> allAreas;
  uint32_t structureVersion = 0;   // bumps when areas / lights change
  uint32_t stateVersion = 0;       // bumps when any light state changes

  void reconfigure();                    // settings.haUrl / haToken changed: reconnect with them
  void refresh();                        // settings.hiddenAreas changed: reload the areas

  void setLevel(int light, int pct);     // 0 = off
  void setAreaPower(int area, bool on);

 private:
  WsClient ws;
  String url, token, host, path;
  uint16_t port = 8123;
  bool secure = false;
  bool authed = false, structureLoaded = false;
  uint32_t nextId = 1, tplId = 0, subId = 0;
  uint32_t lastAttempt = 0, lastStructure = 0, retryDelay = 5000;
  uint32_t tryUntil = 0;     // connect regardless of mayConnect until then (settings just changed)
  String err;

  void handle(const char *data, size_t len);
  void requestStructure();
  void subscribeStates();
  void applyStructure(JsonVariantConst arr);
  void applyState(const char *entity, JsonVariantConst st, bool full);
  int findLight(const char *entity);
  bool parseUrl();
};

extern HomeAssistant ha;
