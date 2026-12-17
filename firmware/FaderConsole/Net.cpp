#include "Net.h"
#include "Config.h"
#include "Settings.h"
#include <WiFi.h>
#include <WebServer.h>
#include <DNSServer.h>
#include <ESPmDNS.h>

namespace Net {

static WebServer web(80);
static DNSServer dns;
static bool apOn = false, mdnsOn = false;
static uint32_t wifiStart = 0;
static const char *AP_NAME = "Fader Console Setup";

static String esc(const String &s) {
  String o;
  for (char c : s) {
    if (c == '<') o += "&lt;"; else if (c == '>') o += "&gt;"; else if (c == '"') o += "&quot;"; else if (c == '&') o += "&amp;"; else o += c;
  }
  return o;
}

static const char PAGE_HEAD[] PROGMEM = R"HTML(<!doctype html><html><head><meta name=viewport content="width=device-width,initial-scale=1">
<title>Fader Console</title><style>
body{font-family:system-ui,sans-serif;background:#111;color:#eee;margin:0;padding:16px;max-width:560px}
h1{font-size:22px}h2{font-size:16px;margin-top:22px;color:#9ab}label{display:block;margin:10px 0 4px}
input,select{width:100%;box-sizing:border-box;padding:10px;border-radius:8px;border:1px solid #444;background:#1c1f24;color:#eee;font-size:15px}
input[type=checkbox]{width:auto}button{margin-top:18px;padding:12px 18px;border:0;border-radius:8px;background:#2b6cb0;color:#fff;font-size:16px}
.hint{color:#889;font-size:13px}</style></head><body><h1>Fader Console</h1>)HTML";

static void handleRoot() {
  String p = FPSTR(PAGE_HEAD);
  p += "<p class=hint>Firmware " FW_VERSION " &middot; ";
  p += wifiConnected() ? ("on " + esc(WiFi.SSID()) + " (" + WiFi.localIP().toString() + ")") : String("not on Wi-Fi yet");
  p += "</p><form method=post action=/save>";
  p += "<h2>Wi-Fi</h2><label>Network name</label><input name=ssid list=nets value=\"" + esc(settings.wifiSsid) + "\"><datalist id=nets>";
  int n = WiFi.scanComplete();
  if (n > 0) for (int i = 0; i < n; i++) p += "<option value=\"" + esc(WiFi.SSID(i)) + "\">";
  p += "</datalist><label>Password</label><input name=pass type=password placeholder=\"";
  p += settings.wifiPass.length() ? "(saved - leave blank to keep)" : "";
  p += "\">";
  p += "<h2>Home Assistant</h2><label>Address</label><input name=haUrl placeholder=\"http://homeassistant.local:8123\" value=\"" + esc(settings.haUrl) + "\">";
  p += "<label>Long-lived access token</label><input name=haToken type=password placeholder=\"";
  p += settings.haToken.length() ? "(saved - leave blank to keep)" : "Profile > Security > Long-lived access tokens";
  p += "\"><label>Hide these areas (area ids, comma separated)</label><input name=hide value=\"" + esc(settings.hiddenAreas) + "\">";
  p += "<h2>Console</h2><label><input type=checkbox name=ble value=1";
  if (settings.bleEnabled) p += " checked";
  p += "> Bluetooth to the PC</label><label>Number of RGB LEDs (0 = none)</label><input name=leds type=number min=0 max=200 value=" + String(settings.ledCount) + ">";
  p += "<label>LED brightness (0-255)</label><input name=ledb type=number min=0 max=255 value=" + String(settings.ledBrightness) + ">";
  p += "<label>Screen brightness (10-255)</label><input name=bl type=number min=10 max=255 value=" + String(settings.backlight) + ">";
  p += "<label>Encoder steps per click (4 for most EC11, 2 if it skips)</label><input name=enc type=number min=1 max=8 value=" + String(settings.encStepsPerDetent) + ">";
  p += "<label><input type=checkbox name=encrev value=1";
  if (settings.encReverse) p += " checked";
  p += "> Knob turns the wrong way (reverse it)</label>";
  p += "<label><input type=checkbox name=inv value=1";
  if (settings.screenInvert) p += " checked";
  p += "> Invert fader screen colours (untick if colours look like a negative)</label>";
  p += "<label>Sliders wired the other way round (top reads 0)</label><div>";
  for (int i = 0; i < NUM_FADERS; i++) {
    p += "<label style=\"display:inline-block;margin-right:14px\"><input type=checkbox name=rev" + String(i + 1) + " value=1";
    if (settings.faderReverse & (1 << i)) p += " checked";
    p += "> Fader " + String(i + 1) + "</label>";
  }
  p += "</div><label>Main screen</label><select name=mscr>";
  for (uint8_t t = 0; t <= 1; t++) {
    p += "<option value=" + String(t) + (settings.mainScreen == t ? " selected>" : ">");
    p += t == 1 ? "3.5&quot; ST7796 (320x480)" : "3.2&quot; ILI9341 (240x320)";
    p += "</option>";
  }
  p += "</select><label><input type=checkbox name=minv value=1";
  if (settings.mainInvert) p += " checked";
  p += "> Invert main screen colours (3.5&quot; IPS screens usually need this)</label>";
  p += "<h2>Updates</h2><label><input type=checkbox name=upd value=1";
  if (settings.autoUpdate) p += " checked";
  p += "> Install new firmware automatically</label><label>GitHub repository</label><input name=repo value=\"" + esc(settings.updateRepo) + "\">";
  p += "<button type=submit>Save and restart</button></form></body></html>";
  web.send(200, "text/html", p);
}

static void handleSave() {
  auto arg = [](const char *k) { String v = web.arg(k); v.trim(); return v; };
  if (web.hasArg("ssid")) settings.wifiSsid = arg("ssid");
  if (arg("pass").length()) settings.wifiPass = web.arg("pass");
  settings.haUrl = arg("haUrl");
  if (arg("haToken").length()) settings.haToken = arg("haToken");
  settings.hiddenAreas = arg("hide");
  settings.bleEnabled = web.hasArg("ble");
  settings.ledCount = constrain(arg("leds").toInt(), 0, 200);
  settings.ledBrightness = constrain(arg("ledb").toInt(), 0, 255);
  settings.backlight = constrain(arg("bl").toInt(), 10, 255);
  settings.encStepsPerDetent = constrain(arg("enc").toInt(), 1, 8);
  settings.encReverse = web.hasArg("encrev");
  settings.screenInvert = web.hasArg("inv");
  settings.faderReverse = 0;
  for (int i = 0; i < NUM_FADERS; i++) if (web.hasArg(("rev" + String(i + 1)).c_str())) settings.faderReverse |= 1 << i;
  if (web.hasArg("mscr")) settings.mainScreen = constrain(arg("mscr").toInt(), 0, 1);
  settings.mainInvert = web.hasArg("minv");
  settings.autoUpdate = web.hasArg("upd");
  if (arg("repo").length()) settings.updateRepo = arg("repo");
  settings.save();
  web.send(200, "text/html", String(FPSTR(PAGE_HEAD)) + "<p>Saved. Restarting...</p></body></html>");
  delay(800);
  ESP.restart();
}

static void startSetupNetwork() {
  if (apOn) return;
  WiFi.mode(WIFI_AP_STA);
  WiFi.softAP(AP_NAME);
  dns.start(53, "*", WiFi.softAPIP());
  apOn = true;
}

static void stopSetupNetwork() {
  if (!apOn) return;
  dns.stop();
  WiFi.softAPdisconnect(true);
  WiFi.mode(WIFI_STA);
  apOn = false;
}

void begin() {
  WiFi.persistent(false);
  WiFi.setHostname("fader-console");
  WiFi.mode(WIFI_STA);
  WiFi.setSleep(false);                          // lower latency for Home Assistant
  if (settings.wifiSsid.length()) WiFi.begin(settings.wifiSsid.c_str(), settings.wifiPass.c_str());
  else startSetupNetwork();
  wifiStart = millis();
  WiFi.scanNetworks(true);

  web.on("/", HTTP_GET, handleRoot);
  web.on("/save", HTTP_POST, handleSave);
  web.onNotFound([]() {                           // captive portal: send everything to the page
    web.sendHeader("Location", String("http://") + (apOn ? WiFi.softAPIP().toString() : WiFi.localIP().toString()) + "/");
    web.send(302, "text/plain", "");
  });
  web.begin();
}

void loop() {
  web.handleClient();
  if (apOn) dns.processNextRequest();

  if (wifiConnected()) {
    if (!mdnsOn) { mdnsOn = MDNS.begin("fader-console"); if (mdnsOn) MDNS.addService("http", "tcp", 80); }
    if (apOn && millis() - wifiStart > 5000) stopSetupNetwork();   // got on Wi-Fi: close the setup network
  } else {
    if (settings.wifiSsid.length() && !apOn && millis() - wifiStart > 30000) startSetupNetwork();
    static uint32_t lastRetry = 0;
    if (settings.wifiSsid.length() && millis() - lastRetry > 15000) { lastRetry = millis(); WiFi.reconnect(); }
  }
  static uint32_t lastScan = 0;
  if (apOn && millis() - lastScan > 20000 && WiFi.scanComplete() != WIFI_SCAN_RUNNING) { lastScan = millis(); WiFi.scanNetworks(true); }
}

void reconnect() {
  WiFi.disconnect();
  wifiStart = millis();
  if (settings.wifiSsid.length()) WiFi.begin(settings.wifiSsid.c_str(), settings.wifiPass.c_str());
  else if (!apOn) startSetupNetwork();
}

bool wifiConnected() { return WiFi.status() == WL_CONNECTED; }
bool setupNetworkActive() { return apOn; }
String ip() { return wifiConnected() ? WiFi.localIP().toString() : (apOn ? WiFi.softAPIP().toString() : String("")); }
String setupNetworkName() { return AP_NAME; }

String resolve(const String &host) {
  if (!host.endsWith(".local") || !mdnsOn) return host;
  IPAddress a = MDNS.queryHost(host.substring(0, host.length() - 6), 2000);
  return a == IPAddress() ? host : a.toString();
}

}  // namespace Net
