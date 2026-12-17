#include "Settings.h"
#include <Preferences.h>

Settings settings;
static Preferences prefs;

void Settings::load() {
  prefs.begin("console", true);
  wifiSsid = prefs.getString("ssid", "");
  wifiPass = prefs.getString("pass", "");
  haUrl = prefs.getString("haUrl", "");
  haToken = prefs.getString("haToken", "");
  autoUpdate = prefs.getBool("autoUpd", true);
  updateRepo = prefs.getString("repo", DEFAULT_UPDATE_REPO);
  mode = (ConsoleMode)prefs.getUChar("mode", 0);
  bleEnabled = prefs.getBool("ble", true);
  blePeer = prefs.getString("blePeer", "");
  ledCount = prefs.getUChar("ledCount", 8);
  ledBrightness = prefs.getUChar("ledBright", 40);
  backlight = prefs.getUChar("backlight", 200);
  encStepsPerDetent = prefs.getUChar("encSteps", 4);
  encReverse = prefs.getBool("encRev", false);
  screenInvert = prefs.getBool("scrInv", true);
  mainInvert = prefs.getBool("mainInv", false);
  mainFlip = prefs.getBool("mainFlip", false);
  mainScreen = prefs.getUChar("mainScr", 0);
  faderReverse = prefs.getUChar("fadRev", 0) & 0x0F;
  hiddenAreas = prefs.getString("hideAreas", "");
  prefs.end();
  if (updateRepo.length() == 0) updateRepo = DEFAULT_UPDATE_REPO;
  if (encStepsPerDetent == 0) encStepsPerDetent = 4;
  if (mainScreen > 1) mainScreen = 0;
}

void Settings::save() {
  prefs.begin("console", false);
  prefs.putString("ssid", wifiSsid);
  prefs.putString("pass", wifiPass);
  prefs.putString("haUrl", haUrl);
  prefs.putString("haToken", haToken);
  prefs.putBool("autoUpd", autoUpdate);
  prefs.putString("repo", updateRepo);
  prefs.putUChar("mode", (uint8_t)mode);
  prefs.putBool("ble", bleEnabled);
  prefs.putString("blePeer", blePeer);
  prefs.putUChar("ledCount", ledCount);
  prefs.putUChar("ledBright", ledBrightness);
  prefs.putUChar("backlight", backlight);
  prefs.putUChar("encSteps", encStepsPerDetent);
  prefs.putBool("encRev", encReverse);
  prefs.putBool("scrInv", screenInvert);
  prefs.putBool("mainInv", mainInvert);
  prefs.putBool("mainFlip", mainFlip);
  prefs.putUChar("mainScr", mainScreen);
  prefs.putUChar("fadRev", faderReverse);
  prefs.putString("hideAreas", hiddenAreas);
  prefs.end();
}

void Settings::resetAll() {
  prefs.begin("console", false);
  prefs.clear();
  prefs.end();
  *this = Settings();
}
