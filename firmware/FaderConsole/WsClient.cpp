#include "WsClient.h"
#include <mbedtls/base64.h>
#include <esp_random.h>

static const size_t MAX_MESSAGE = 2 * 1024 * 1024;   // 2 MB, lives in PSRAM

bool WsClient::connect(const String &host, uint16_t port, const String &path, bool secure) {
  close();
  if (secure) { tls.setInsecure(); cl = &tls; }      // local Home Assistant often uses a self-signed certificate
  else cl = &plain;
  // short timeouts: this runs on the console's main loop (see HomeAssistant::loop). The timeout
  // overloads aren't virtual, so each is called on its own client (else TLS would be skipped).
  bool ok = secure ? tls.connect(host.c_str(), port, 1500) : plain.connect(host.c_str(), port, 1500);
  if (!ok) { cl = nullptr; return false; }

  uint8_t key[16];
  for (auto &b : key) b = esp_random() & 0xFF;
  unsigned char keyB64[32];
  size_t olen = 0;
  mbedtls_base64_encode(keyB64, sizeof keyB64, &olen, key, sizeof key);
  keyB64[olen] = 0;

  String req = "GET " + path + " HTTP/1.1\r\nHost: " + host + ":" + String(port) +
               "\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: " + String((char *)keyB64) +
               "\r\nSec-WebSocket-Version: 13\r\n\r\n";
  cl->print(req);

  // read the HTTP response headers
  String head;
  uint32_t t0 = millis();
  while (millis() - t0 < 2500) {
    while (cl->available()) {
      char c = cl->read();
      head += c;
      if (head.endsWith("\r\n\r\n")) goto done;
      if (head.length() > 4096) { close(); return false; }
    }
    if (!cl->connected()) break;
    delay(2);
  }
  close();
  return false;
done:
  if (head.indexOf(" 101") < 0) { close(); return false; }
  open = true;
  resetRx();
  return true;
}

void WsClient::close() {
  if (cl) cl->stop();
  cl = nullptr;
  open = false;
  resetRx();
}

bool WsClient::connected() { return open && cl && cl->connected(); }

void WsClient::resetRx() {
  hdrLen = 0; hdrNeed = 2; payLen = payGot = 0; inPayload = false;
  msgLen = 0; ctrlLen = 0; msgOpcode = 0;
}

bool WsClient::sendFrame(uint8_t op, const uint8_t *data, size_t len) {
  if (!connected()) return false;
  uint8_t h[14];
  size_t n = 0;
  h[n++] = 0x80 | op;
  if (len < 126) h[n++] = 0x80 | len;
  else if (len < 65536) { h[n++] = 0x80 | 126; h[n++] = len >> 8; h[n++] = len & 0xFF; }
  else { h[n++] = 0x80 | 127; for (int i = 7; i >= 0; i--) h[n++] = (uint64_t)len >> (8 * i) & 0xFF; }
  uint8_t mask[4];
  for (auto &b : mask) b = esp_random() & 0xFF;
  memcpy(h + n, mask, 4);
  n += 4;
  if (cl->write(h, n) != n) return false;
  uint8_t buf[256];
  for (size_t off = 0; off < len; off += sizeof buf) {
    size_t k = min(sizeof buf, len - off);
    for (size_t i = 0; i < k; i++) buf[i] = data[off + i] ^ mask[(off + i) & 3];
    if (cl->write(buf, k) != k) return false;
  }
  return true;
}

bool WsClient::sendText(const String &text) { return sendFrame(0x1, (const uint8_t *)text.c_str(), text.length()); }

bool WsClient::appendMsg(const uint8_t *data, size_t len) {
  if (msgLen + len + 1 > msgCap) {
    size_t cap = max((size_t)8192, msgCap * 2);
    while (cap < msgLen + len + 1) cap *= 2;
    if (cap > MAX_MESSAGE) return false;
    char *nb = (char *)ps_realloc(msg, cap);
    if (!nb) return false;
    msg = nb;
    msgCap = cap;
  }
  memcpy(msg + msgLen, data, len);
  msgLen += len;
  msg[msgLen] = 0;
  return true;
}

void WsClient::poll() {
  if (!open || !cl) return;
  if (!cl->connected()) { close(); return; }
  uint8_t buf[1024];
  int budget = 64;
  while (cl->available() && budget--) {
    if (!inPayload) {
      // collect the frame header
      while (hdrLen < hdrNeed && cl->available()) hdr[hdrLen++] = cl->read();
      if (hdrLen < hdrNeed) return;
      if (hdrNeed == 2) {
        uint8_t l7 = hdr[1] & 0x7F;
        hdrNeed = 2 + (l7 == 126 ? 2 : l7 == 127 ? 8 : 0) + ((hdr[1] & 0x80) ? 4 : 0);
        if (hdrLen < hdrNeed) continue;
      }
      fin = hdr[0] & 0x80;
      opcode = hdr[0] & 0x0F;
      uint8_t l7 = hdr[1] & 0x7F;
      if (l7 < 126) payLen = l7;
      else if (l7 == 126) payLen = (hdr[2] << 8) | hdr[3];
      else { payLen = 0; for (int i = 0; i < 8; i++) payLen = (payLen << 8) | hdr[2 + i]; }
      payGot = 0;
      inPayload = true;
      ctrlLen = 0;
      if (opcode == 0x1 || opcode == 0x2) { msgOpcode = opcode; msgLen = 0; }
      if (payLen > MAX_MESSAGE) { close(); return; }
    }
    // payload (servers never mask)
    while (payGot < payLen && cl->available()) {
      size_t want = min((uint64_t)sizeof buf, payLen - payGot);
      int got = cl->read(buf, want);
      if (got <= 0) break;
      payGot += got;
      if (opcode >= 0x8) { size_t k = min((size_t)got, sizeof ctrl - ctrlLen); memcpy(ctrl + ctrlLen, buf, k); ctrlLen += k; }
      else if (!appendMsg(buf, got)) { close(); return; }
    }
    if (payGot < payLen) return;
    // frame complete
    inPayload = false;
    hdrLen = 0;
    hdrNeed = 2;
    if (opcode == 0x9) sendFrame(0xA, ctrl, ctrlLen);          // ping -> pong
    else if (opcode == 0x8) { close(); return; }               // server closed
    else if (opcode <= 0x2 && fin) {
      if (cb && msgOpcode == 0x1) cb(msg ? msg : "", msgLen);
      msgLen = 0;
    }
  }
}
