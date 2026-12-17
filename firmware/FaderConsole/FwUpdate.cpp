#include "FwUpdate.h"
#include "Config.h"
#include "PcLink.h"
#include "Screens.h"
#include "Ui.h"
#include <Update.h>
#include <mbedtls/base64.h>

namespace FwUpdate {

static const size_t CHUNK_MAX = 4096;          // the PC sends 4 KB a line, one flash sector
static const uint32_t GIVE_UP_MS = 20000;      // nothing from the PC for this long: abandon it

static bool active = false;
static size_t total = 0, written = 0;
static uint32_t lastData = 0, lastDraw = 0;
static uint8_t *buf = nullptr;
static String version;

// CRC-32 as zip and the PC app compute it (polynomial 0xEDB88320)
static uint32_t crc32(const uint8_t *d, size_t n) {
  uint32_t c = 0xFFFFFFFF;
  for (size_t i = 0; i < n; i++) {
    c ^= d[i];
    for (int k = 0; k < 8; k++) c = (c >> 1) ^ (0xEDB88320 & (0 - (c & 1)));
  }
  return ~c;
}

static void showProgress(bool force) {
  if (!force && millis() - lastDraw < 300) return;
  lastDraw = millis();
  int pct = total ? (int)((uint64_t)written * 100 / total) : 0;
  String body = version.length() ? "Installing " + version + " from the PC" : String("Installing from the PC");
  Ui::drawMessage("Updating", body + "\nDon't unplug", pct);
  Screens::pushNow(Screens::MAIN);
}

static void stop() {
  if (active) Update.abort();
  active = false;
  Ui::lockMain(false);                         // the mode draws the main screen again
}

static void fail(const String &why) {
  PcLink::send("FW ERR " + why);
  stop();
}

bool handle(const String &line) {
  if (!line.startsWith("FW")) return false;
  int sp = line.indexOf(' ');
  String cmd = sp < 0 ? line : line.substring(0, sp);
  const char *args = sp < 0 ? "" : line.c_str() + sp + 1;

  if (cmd == "FWBEGIN") {                       // FWBEGIN <size> [version]
    if (active) Update.abort();
    active = false;
    unsigned long size = 0;
    char ver[24] = "";
    sscanf(args, "%lu %23s", &size, ver);
    version = ver;
    if (size == 0) { fail("no size"); return true; }
    if (!Update.begin(size, U_FLASH)) { fail(String("can't start: ") + Update.errorString()); return true; }
    if (!buf) buf = (uint8_t *)ps_malloc(CHUNK_MAX + 8);
    if (!buf) { fail("no memory"); return true; }
    active = true;
    total = size;
    written = 0;
    lastData = millis();
    Ui::lockMain(true);
    showProgress(true);
    PcLink::send("FW READY");
    return true;
  }

  if (cmd == "FWDATA") {                        // FWDATA <offset> <length> <crc32 hex> <base64>
    if (!active) { PcLink::send("FW ERR not started"); return true; }
    unsigned long off = 0, len = 0, crc = 0;
    int used = 0;
    if (sscanf(args, "%lu %lu %lx %n", &off, &len, &crc, &used) < 3 || used <= 0) {
      PcLink::send("FW NAK " + String(written));
      return true;
    }
    if (off != written) { PcLink::send("FW NAK " + String(written)); return true; }
    size_t got = 0;
    const char *b64 = args + used;
    if (len == 0 || len > CHUNK_MAX ||
        mbedtls_base64_decode(buf, CHUNK_MAX + 8, &got, (const unsigned char *)b64, strlen(b64)) != 0 ||
        got != len || crc32(buf, len) != crc) {
      PcLink::send("FW NAK " + String(written));   // damaged on the way: the PC sends it again
      return true;
    }
    if (Update.write(buf, len) != len) { fail(String("write: ") + Update.errorString()); return true; }
    written += len;
    lastData = millis();
    PcLink::send("FW ACK " + String(written));
    showProgress(false);
    return true;
  }

  if (cmd == "FWEND") {
    if (!active) { PcLink::send("FW ERR not started"); return true; }
    if (written != total) { fail("only " + String(written) + " of " + String(total) + " bytes"); return true; }
    showProgress(true);
    if (!Update.end(true)) { fail(String("not installed: ") + Update.errorString()); return true; }
    active = false;
    Ui::drawMessage("Updated", version.length() ? "Installed " + version + "\nRestarting" : String("Restarting"), 100);
    Screens::pushNow(Screens::MAIN);
    PcLink::send("FW DONE");
    PcLink::send("RESTART");
    delay(500);
    ESP.restart();
    return true;
  }

  if (cmd == "FWABORT") {
    stop();
    return true;
  }
  return false;
}

void loop() {
  if (active && millis() - lastData > GIVE_UP_MS) stop();   // the old firmware stays
}

bool busy() { return active; }

}  // namespace FwUpdate
