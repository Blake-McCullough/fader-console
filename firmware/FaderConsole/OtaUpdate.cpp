#include "OtaUpdate.h"
#include "Config.h"
#include "Net.h"
#include "Settings.h"
#include "Screens.h"
#include "Ui.h"
#include <HTTPClient.h>
#include <HTTPUpdate.h>
#include <NetworkClientSecure.h>
#include <ArduinoJson.h>

namespace OtaUpdate {

static String latest, assetUrl, stat = "Not checked yet";
static uint32_t lastCheck = 0, wifiSince = 0;
static bool checkedOnce = false, pendingInstall = false;
// Builds from the Arduino IDE are "-dev": they still check, but only install when asked from the menu,
// so a test build isn't replaced by the release two minutes after flashing it.
static bool devBuild() { return String(FW_VERSION).indexOf("-dev") >= 0; }

// "v1.2.3" > "1.2.0" ?
static bool newer(const String &a, const String &b) {
  int x[3] = {0}, y[3] = {0};
  sscanf(a.c_str() + (a.startsWith("v") ? 1 : 0), "%d.%d.%d", &x[0], &x[1], &x[2]);
  sscanf(b.c_str() + (b.startsWith("v") ? 1 : 0), "%d.%d.%d", &y[0], &y[1], &y[2]);
  for (int i = 0; i < 3; i++) if (x[i] != y[i]) return x[i] > y[i];
  return false;
}

static void progress(int done, int total) {
  static uint32_t last = 0;
  if (millis() - last < 300 && done < total) return;
  last = millis();
  int pct = total > 0 ? (int)((int64_t)done * 100 / total) : 0;
  Ui::drawMessage("Updating", "Installing " + latest + "\nDon't unplug", pct);
  Screens::pushNow(Screens::MAIN);
}

static bool install() {
  if (assetUrl.isEmpty()) return false;
  NetworkClientSecure client;
  client.useBuiltinCACertBundle();
  httpUpdate.setFollowRedirects(HTTPC_FORCE_FOLLOW_REDIRECTS);
  httpUpdate.rebootOnUpdate(true);
  httpUpdate.onProgress(progress);
  Ui::drawMessage("Updating", "Downloading " + latest, 0);
  Screens::pushNow(Screens::MAIN);
  t_httpUpdate_return r = httpUpdate.update(client, assetUrl);
  if (r == HTTP_UPDATE_FAILED) stat = "Update failed: " + httpUpdate.getLastErrorString();
  return false;   // on success the console restarts before we get here
}

bool checkNow(bool doInstall) {
  lastCheck = millis();
  checkedOnce = true;
  if (!Net::wifiConnected()) { stat = "No Wi-Fi"; return false; }
  NetworkClientSecure client;
  client.useBuiltinCACertBundle();
  HTTPClient http;
  String url = "https://api.github.com/repos/" + settings.updateRepo + "/releases/latest";
  if (!http.begin(client, url)) { stat = "Can't reach GitHub"; return false; }
  http.setUserAgent("fader-console/" FW_VERSION);
  http.addHeader("Accept", "application/vnd.github+json");
  int code = http.GET();
  if (code != 200) { stat = "GitHub said " + String(code); http.end(); return false; }

  JsonDocument filter;
  filter["tag_name"] = true;
  filter["assets"][0]["name"] = true;
  filter["assets"][0]["browser_download_url"] = true;
  JsonDocument doc;
  DeserializationError e = deserializeJson(doc, http.getStream(), DeserializationOption::Filter(filter));
  http.end();
  if (e) { stat = "Bad reply from GitHub"; return false; }

  latest = doc["tag_name"] | "";
  assetUrl = "";
  for (JsonVariantConst a : doc["assets"].as<JsonArrayConst>())
    if (strcmp(a["name"] | "", FW_ASSET_NAME) == 0) assetUrl = a["browser_download_url"] | "";
  if (latest.isEmpty() || assetUrl.isEmpty()) { stat = "No firmware in the latest release"; return false; }
  if (!newer(latest, FW_VERSION)) { stat = "Up to date (" FW_VERSION ")"; return false; }
  stat = "New version " + latest;
  if (doInstall) install();
  return true;
}

void loop(bool idle) {
  if (!Net::wifiConnected()) { wifiSince = 0; return; }
  if (!wifiSince) wifiSince = millis();
  // first check 30 s after joining Wi-Fi, then every 6 hours
  bool due = (!checkedOnce && millis() - wifiSince > 30000) || (checkedOnce && millis() - lastCheck > 6UL * 3600 * 1000);
  if (due) pendingInstall = checkNow(false) && settings.autoUpdate && !devBuild();
  if (pendingInstall && idle) { pendingInstall = false; install(); }
}

String latestVersion() { return latest; }
String status() { return stat; }

}  // namespace OtaUpdate
