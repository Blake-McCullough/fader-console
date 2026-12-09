// Persistent settings (stored in flash, survive power-off and updates)
#pragma once
#include <Arduino.h>
#include "Config.h"

struct Settings {
  // network
  String wifiSsid, wifiPass;
  String haUrl;          // e.g. http://homeassistant.local:8123
  String haToken;        // Home Assistant long-lived access token
  // updates
  bool autoUpdate = true;
  String updateRepo = DEFAULT_UPDATE_REPO;
  // console
  ConsoleMode mode = ConsoleMode::PcVolume;
  bool bleEnabled = true;
  String blePeer;        // locked PC (Bluetooth address), empty = accept the first one
  uint8_t ledCount = 8;
  uint8_t ledBrightness = 40;   // 0..255
  uint8_t backlight = 200;      // 0..255
  uint8_t encStepsPerDetent = 4;
  bool screenInvert = true;     // most 0.96" IPS modules need colour inversion
  bool mainInvert = false;      // main screen colours inverted (TN 3.2" boards: off, IPS ones: usually on)
  bool mainFlip = false;        // main screen turned upside down (depends which way round it's mounted)
  String hiddenAreas;           // comma separated Home Assistant area ids to skip

  void load();
  void save();
  void resetAll();
};

extern Settings settings;
