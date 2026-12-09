#include "Icons.h"
#include <LittleFS.h>

namespace Icons {

static bool fsOk = false;

struct Slot { String id; uint16_t *px = nullptr; uint32_t used = 0; };
static Slot cache[10];

static String pathFor(const String &id) { return "/icons/" + id + ".565"; }
static bool validId(const String &id) {
  if (id.length() == 0 || id.length() > 24) return false;
  for (char c : id) if (!isalnum((unsigned char)c) && c != '_' && c != '-') return false;
  return true;
}

void begin() {
  fsOk = LittleFS.begin(true);
  if (fsOk && !LittleFS.exists("/icons")) LittleFS.mkdir("/icons");
}

bool has(const String &id) {
  if (!validId(id)) return false;
  for (auto &s : cache) if (s.px && s.id == id) return true;
  return fsOk && LittleFS.exists(pathFor(id));
}

bool store(const String &id, int w, int h, const uint8_t *data, size_t len) {
  if (!fsOk || !validId(id) || w != SIZE || h != SIZE || len != (size_t)SIZE * SIZE * 2) return false;
  File f = LittleFS.open(pathFor(id), "w");
  if (!f) return false;
  bool ok = f.write(data, len) == len;
  f.close();
  for (auto &s : cache) if (s.px && s.id == id) { memcpy(s.px, data, len); }
  return ok;
}

static uint16_t *load(const String &id) {
  for (auto &s : cache) if (s.px && s.id == id) { s.used = millis(); return s.px; }
  if (!fsOk || !validId(id)) return nullptr;
  File f = LittleFS.open(pathFor(id), "r");
  if (!f) return nullptr;
  Slot *victim = &cache[0];
  for (auto &s : cache) { if (!s.px) { victim = &s; break; } if (s.used < victim->used) victim = &s; }
  if (!victim->px) victim->px = (uint16_t *)ps_malloc(SIZE * SIZE * 2);
  if (!victim->px) { f.close(); return nullptr; }
  size_t n = f.read((uint8_t *)victim->px, SIZE * SIZE * 2);
  f.close();
  if (n != (size_t)SIZE * SIZE * 2) { victim->id = ""; return nullptr; }
  victim->id = id;
  victim->used = millis();
  return victim->px;
}

bool draw(GFXcanvas16 &c, const String &id, int x, int y) {
  uint16_t *px = load(id);
  if (!px) return false;
  c.drawRGBBitmap(x, y, px, SIZE, SIZE);
  return true;
}

void clearAll() {
  for (auto &s : cache) s.id = "";
  if (!fsOk) return;
  File dir = LittleFS.open("/icons");
  if (!dir) return;
  for (File f = dir.openNextFile(); f; f = dir.openNextFile()) {
    String p = String("/icons/") + f.name();
    f.close();
    LittleFS.remove(p);
  }
}

}  // namespace Icons
