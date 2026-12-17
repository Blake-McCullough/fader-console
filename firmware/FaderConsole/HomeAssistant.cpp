#include "HomeAssistant.h"
#include "Net.h"
#include "Settings.h"
#include <ArduinoJson.h>
#include <algorithm>

HomeAssistant ha;

// Home Assistant renders this for us: every area that has lights, plus "Other" for lights without an area.
// Output: [{"id":"kitchen","n":"Kitchen","e":["light.kitchen_main", ...]}, ...]
static const char *STRUCTURE_TEMPLATE =
    "{%- set all = states.light | map(attribute='entity_id') | list -%}"
    "{%- set ns = namespace(out=[], used=[]) -%}"
    "{%- for a in areas() -%}"
    "{%- set ls = area_entities(a) | select('in', all) | list -%}"
    "{%- if ls -%}{%- set ns.used = ns.used + ls -%}"
    "{%- set ns.out = ns.out + [{'id': a, 'n': area_name(a), 'e': ls}] -%}{%- endif -%}"
    "{%- endfor -%}"
    "{%- set rest = all | reject('in', ns.used) | list -%}"
    "{%- if rest -%}{%- set ns.out = ns.out + [{'id': '_other', 'n': 'Other', 'e': rest}] -%}{%- endif -%}"
    "{{ ns.out | tojson }}";

bool HomeAssistant::parseUrl() {
  String u = url;
  u.trim();
  secure = u.startsWith("https://");
  if (u.startsWith("http://")) u = u.substring(7);
  else if (u.startsWith("https://")) u = u.substring(8);
  int slash = u.indexOf('/');
  String hostPort = slash >= 0 ? u.substring(0, slash) : u;
  int colon = hostPort.indexOf(':');
  host = colon >= 0 ? hostPort.substring(0, colon) : hostPort;
  port = colon >= 0 ? hostPort.substring(colon + 1).toInt() : (secure ? 443 : 8123);
  path = "/api/websocket";
  return host.length() > 0;
}

void HomeAssistant::begin() {
  url = settings.haUrl;
  token = settings.haToken;
  if (configured() && !parseUrl()) err = "Bad Home Assistant address";
  ws.onMessage([this](const char *d, size_t n) { handle(d, n); });
}

void HomeAssistant::reconfigure() {
  url = settings.haUrl;
  token = settings.haToken;
  err = "";
  if (configured() && !parseUrl()) err = "Bad Home Assistant address";
  ws.close();
  authed = false;
  structureLoaded = false;
  areas.clear();
  lights.clear();
  allAreas.clear();
  structureVersion++;
  lastAttempt = 0;
  retryDelay = 0;
  tryUntil = millis() + 60000;               // so the PC app shows whether the new settings work
}

void HomeAssistant::refresh() {
  if (online()) requestStructure();
}

void HomeAssistant::loop(bool mayConnect) {
  if (!configured()) return;
  ws.poll();
  if (!ws.connected()) {
    authed = false;
    if (!mayConnect && (int32_t)(millis() - tryUntil) >= 0) return;
    if (!Net::wifiConnected() || millis() - lastAttempt < retryDelay) return;
    lastAttempt = millis();
    // 5 s after a drop, then longer each time it can't be reached (up to a minute)
    retryDelay = retryDelay < 5000 ? 5000 : retryDelay >= 30000 ? 60000 : retryDelay * 2;
    String target = Net::resolve(host);
    if (!ws.connect(target, port, path, secure)) { err = "Can't reach Home Assistant"; return; }
    err = "";
    retryDelay = 5000;
    return;
  }
  // refresh the area list now and then (areas / lights added in Home Assistant)
  if (authed && millis() - lastStructure > 10UL * 60 * 1000) requestStructure();
}

void HomeAssistant::requestStructure() {
  lastStructure = millis();
  tplId = nextId++;
  JsonDocument d;
  d["id"] = tplId;
  d["type"] = "render_template";
  d["template"] = STRUCTURE_TEMPLATE;
  String s;
  serializeJson(d, s);
  ws.sendText(s);
}

void HomeAssistant::subscribeStates() {
  if (subId) {
    JsonDocument u;
    u["id"] = nextId++;
    u["type"] = "unsubscribe_events";
    u["subscription"] = subId;
    String s;
    serializeJson(u, s);
    ws.sendText(s);
  }
  subId = nextId++;
  JsonDocument d;
  d["id"] = subId;
  d["type"] = "subscribe_entities";
  JsonArray ids = d["entity_ids"].to<JsonArray>();
  for (auto &l : lights) ids.add(l.id);
  String s;
  serializeJson(d, s);
  ws.sendText(s);
}

int HomeAssistant::findLight(const char *entity) {
  for (size_t i = 0; i < lights.size(); i++) if (lights[i].id == entity) return i;
  return -1;
}

void HomeAssistant::applyStructure(JsonVariantConst arr) {
  std::vector<HaLight> old = lights;
  areas.clear();
  lights.clear();
  allAreas.clear();
  for (JsonVariantConst a : arr.as<JsonArrayConst>()) {
    HaArea area;
    area.id = a["id"].as<const char *>();
    area.name = a["n"] | area.id.c_str();
    allAreas.push_back({area.id, area.name});
    String hidden = "," + settings.hiddenAreas + ",";
    if (hidden.indexOf("," + area.id + ",") >= 0) continue;
    for (JsonVariantConst e : a["e"].as<JsonArrayConst>()) {
      HaLight l;
      l.id = e.as<const char *>();
      l.name = l.id.substring(6);
      for (auto &o : old) if (o.id == l.id) { l = o; break; }    // keep what we already know
      area.lights.push_back(lights.size());
      lights.push_back(l);
    }
    std::sort(area.lights.begin(), area.lights.end(), [this](int x, int y) { return lights[x].name < lights[y].name; });
    if (!area.lights.empty()) areas.push_back(area);
  }
  structureLoaded = true;
  structureVersion++;
  subscribeStates();
}

void HomeAssistant::applyState(const char *entity, JsonVariantConst st, bool full) {
  int i = findLight(entity);
  if (i < 0) return;
  HaLight &l = lights[i];
  if (st["s"].is<const char *>()) l.on = strcmp(st["s"], "on") == 0;
  JsonVariantConst a = st["a"];
  if (a["friendly_name"].is<const char *>()) {
    l.name = a["friendly_name"].as<const char *>();
    structureVersion++;
  }
  if (a["brightness"].is<int>()) l.bri = a["brightness"].as<int>();
  else if (full) l.bri = l.on ? 255 : 0;
  if (a["rgb_color"].is<JsonArrayConst>()) {
    JsonArrayConst c = a["rgb_color"];
    l.rgb = ((uint32_t)(c[0] | 255) << 16) | ((uint32_t)(c[1] | 180) << 8) | (uint32_t)(c[2] | 107);
  }
  if (a["supported_color_modes"].is<JsonArrayConst>()) {
    bool dim = false;
    for (JsonVariantConst m : a["supported_color_modes"].as<JsonArrayConst>()) if (strcmp(m | "", "onoff") != 0) dim = true;
    l.dimmable = dim;
  }
  if (!l.on) l.bri = 0;
  else if (l.bri == 0) l.bri = 255;
  l.known = true;
}

void HomeAssistant::handle(const char *data, size_t len) {
  JsonDocument doc;
  if (deserializeJson(doc, data, len)) return;
  const char *type = doc["type"] | "";

  if (!strcmp(type, "auth_required")) {
    JsonDocument a;
    a["type"] = "auth";
    a["access_token"] = token;
    String s;
    serializeJson(a, s);
    ws.sendText(s);
    return;
  }
  if (!strcmp(type, "auth_ok")) { authed = true; err = ""; subId = 0; requestStructure(); return; }
  if (!strcmp(type, "auth_invalid")) { err = "Home Assistant token rejected"; ws.close(); lastAttempt = millis(); retryDelay = 60000; return; }

  uint32_t id = doc["id"] | 0;
  if (!strcmp(type, "result") && !(doc["success"] | true)) {
    if (id == tplId) err = String("Template error: ") + (doc["error"]["message"] | "?");
    return;
  }
  if (strcmp(type, "event") != 0) return;
  JsonVariantConst ev = doc["event"];

  if (id == tplId && tplId) {
    JsonVariantConst r = ev["result"];
    if (r.is<JsonArrayConst>()) applyStructure(r);
    else if (r.is<const char *>()) {                 // came back as text: parse it ourselves
      JsonDocument inner;
      if (!deserializeJson(inner, r.as<const char *>())) applyStructure(inner.as<JsonVariantConst>());
    }
    // one answer is enough; stop it re-rendering on every light change
    JsonDocument u;
    u["id"] = nextId++;
    u["type"] = "unsubscribe_events";
    u["subscription"] = tplId;
    String s;
    serializeJson(u, s);
    ws.sendText(s);
    tplId = 0;
    return;
  }
  if (id == subId && subId) {
    bool changed = false;
    for (JsonPairConst p : ev["a"].as<JsonObjectConst>()) { applyState(p.key().c_str(), p.value(), true); changed = true; }
    for (JsonPairConst p : ev["c"].as<JsonObjectConst>()) {
      JsonVariantConst plus = p.value()["+"];
      if (!plus.isNull()) applyState(p.key().c_str(), plus, false);
      changed = true;
    }
    if (changed) stateVersion++;
  }
}

void HomeAssistant::setLevel(int li, int pct) {
  if (!online() || li < 0 || li >= (int)lights.size()) return;
  HaLight &l = lights[li];
  JsonDocument d;
  d["id"] = nextId++;
  d["type"] = "call_service";
  d["domain"] = "light";
  if (pct <= 0) d["service"] = "turn_off";
  else {
    d["service"] = "turn_on";
    if (l.dimmable) d["service_data"]["brightness_pct"] = pct;
  }
  d["target"]["entity_id"] = l.id;
  String s;
  serializeJson(d, s);
  ws.sendText(s);
  // show it straight away; Home Assistant will confirm
  l.on = pct > 0;
  l.bri = pct > 0 ? (uint8_t)lroundf(pct * 2.55f) : 0;
  stateVersion++;
}

void HomeAssistant::setAreaPower(int ai, bool on) {
  if (!online() || ai < 0 || ai >= (int)areas.size()) return;
  JsonDocument d;
  d["id"] = nextId++;
  d["type"] = "call_service";
  d["domain"] = "light";
  d["service"] = on ? "turn_on" : "turn_off";
  JsonArray ids = d["target"]["entity_id"].to<JsonArray>();
  for (int li : areas[ai].lights) ids.add(lights[li].id);
  String s;
  serializeJson(d, s);
  ws.sendText(s);
}
