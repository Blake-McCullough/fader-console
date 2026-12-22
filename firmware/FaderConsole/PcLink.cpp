#include "PcLink.h"
#include "Config.h"
#include "Settings.h"
#include <BLEDevice.h>
#include <BLEServer.h>
#include <BLEUtils.h>
#include <freertos/stream_buffer.h>

namespace PcLink {

enum Transport : uint8_t { LINK_NONE = 0, LINK_USB, LINK_UART, LINK_BLE };

static const size_t LINK_LINE_MAX = 49152;      // big enough for a 128x128 NOWART line (~44 KB)
struct LineBuf { char *buf = nullptr; size_t len = 0; bool overflow = false; };
static LineBuf lbUsb, lbUart, lbBle;

static constexpr int QN = 24;
static String inQ[QN];
static int qh = 0, qt = 0;

static Transport active = LINK_NONE;
static uint32_t lastRx = 0;
// The PC pings every 2 s; this long without a line and the link counts as gone (the channels are
// cleared). Long enough for a short stall (a Wi-Fi hiccup) not to count.
static const uint32_t SILENT_MS = 10000;

// ------------------------------- Bluetooth LE (Nordic UART service) ----------------
#define NUS_SERVICE "6E400001-B5A3-F393-E0A9-E50E24DCCA9E"
#define NUS_RX      "6E400002-B5A3-F393-E0A9-E50E24DCCA9E"   // PC writes here
#define NUS_TX      "6E400003-B5A3-F393-E0A9-E50E24DCCA9E"   // we notify here

static BLEServer *server = nullptr;
static BLECharacteristic *txChar = nullptr;
static volatile bool bleConn = false;
static volatile uint16_t bleConnId = 0, bleMtu = 23;
static volatile bool pairing = false;
static bool bleStarted = false;

// What the PC writes waits here for the loop. The Bluetooth task must never wait for room: while
// it waits, its few buffers fill up, and it refuses writes ("Insufficient Resources") or loses
// them without a word. So the buffer is big (64 KB, in PSRAM), and a write that doesn't fit is
// dropped, with the place it went missing noted: the line it fell in is thrown away rather than
// read wrong. A new connection is noted the same way, so half a line left from the last one
// isn't glued to the first line of the next.
static const size_t BLE_IN_SIZE = 65536;
static StreamBufferHandle_t bleIn = nullptr;
static StaticStreamBuffer_t bleInStruct;
static volatile uint32_t bleInBytes = 0;     // bytes put in so far (Bluetooth task)
static uint32_t bleReadBytes = 0;            // bytes taken out so far (loop)
static volatile uint32_t bleLostBytes = 0;   // bytes dropped since the console started
static constexpr int MARKS = 16;
static volatile uint32_t markAt[MARKS];      // the byte count where something happened
static volatile bool markNew[MARKS];         // a new connection (else bytes went missing)
static volatile int markHead = 0;            // written by the Bluetooth task
static int markTail = 0;                     // read by the loop

static void mark(bool newConnection) {       // Bluetooth task only
  int last = (markHead + MARKS - 1) % MARKS;
  if (markHead != markTail && markAt[last] == bleInBytes && markNew[last] == newConnection) return;
  int n = (markHead + 1) % MARKS;
  if (n == markTail) return;                 // 16 not yet read: the loop is far behind anyway
  markAt[markHead] = bleInBytes;
  markNew[markHead] = newConnection;
  markHead = n;
}

static String addrToString(const uint8_t *a) {
  char s[18];
  snprintf(s, sizeof s, "%02X:%02X:%02X:%02X:%02X:%02X", a[5], a[4], a[3], a[2], a[1], a[0]);
  return s;
}

class ServerCb : public BLEServerCallbacks {
#if CONFIG_NIMBLE_ENABLED
  void onConnect(BLEServer *s, ble_gap_conn_desc *desc) override {
    bleConnId = desc->conn_handle;
    // lock to one PC, but only for addresses that don't change (public / static random)
    const ble_addr_t &a = desc->peer_id_addr;
    bool stable = a.type == BLE_ADDR_PUBLIC || (a.type == BLE_ADDR_RANDOM && (a.val[5] & 0xC0) == 0xC0);
    String addr = addrToString(a.val);
    if (stable) {
      if (settings.blePeer.length() == 0 || pairing) {
        settings.blePeer = addr;
        settings.save();
        pairing = false;
      } else if (settings.blePeer != addr) {
        s->disconnect(desc->conn_handle);
        return;
      }
    }
    mark(true);
    bleConn = true;
  }
  void onDisconnect(BLEServer *, ble_gap_conn_desc *) override {
    bleConn = false;
    bleMtu = 23;
    BLEDevice::startAdvertising();
  }
  void onMtuChanged(BLEServer *, ble_gap_conn_desc *, uint16_t mtu) override { bleMtu = mtu; }
#else
  void onConnect(BLEServer *) override { mark(true); bleConn = true; }
  void onDisconnect(BLEServer *) override { bleConn = false; bleMtu = 23; BLEDevice::startAdvertising(); }
#endif
};

class RxCb : public BLECharacteristicCallbacks {
  void onWrite(BLECharacteristic *c) override {
    String v = c->getValue();
    if (!v.length() || !bleIn) return;
    size_t put = xStreamBufferSend(bleIn, v.c_str(), v.length(), 0);   // never wait (see above)
    bleInBytes += put;
    if (put < v.length()) {
      bleLostBytes += v.length() - put;
      mark(false);
    }
  }
};

static void startBle() {
  if (bleStarted) return;
  uint8_t *store = (uint8_t *)ps_malloc(BLE_IN_SIZE + 1);
  bleIn = store ? xStreamBufferCreateStatic(BLE_IN_SIZE, 1, store, &bleInStruct)
                : xStreamBufferCreate(24576, 1);
  BLEDevice::init(DEVICE_NAME);
  BLEDevice::setMTU(517);
  server = BLEDevice::createServer();
  server->setCallbacks(new ServerCb());
  BLEService *svc = server->createService(NUS_SERVICE);
  txChar = svc->createCharacteristic(NUS_TX, BLECharacteristic::PROPERTY_NOTIFY);
  BLECharacteristic *rx = svc->createCharacteristic(NUS_RX, BLECharacteristic::PROPERTY_WRITE | BLECharacteristic::PROPERTY_WRITE_NR);
  rx->setCallbacks(new RxCb());
  svc->start();
  BLEAdvertising *adv = BLEDevice::getAdvertising();
  adv->addServiceUUID(NUS_SERVICE);
  adv->setScanResponse(true);
  BLEDevice::startAdvertising();
  bleStarted = true;
}

// Notifications at least 3 ms apart: a burst (the settings list is ~40 lines) runs the Bluetooth
// stack out of buffers, and the ones that don't fit are lost.
static const uint32_t NOTIFY_GAP_US = 3000;
static uint32_t lastNotify = 0;

static void bleSend(const String &line) {
  if (!bleConn || !txChar) return;
  size_t chunk = max(20, (int)bleMtu - 3);
  const uint8_t *p = (const uint8_t *)line.c_str();
  size_t n = line.length();
  for (size_t off = 0; off < n; off += chunk) {
    size_t len = min(chunk, n - off);
    uint32_t since = micros() - lastNotify;
    if (since < NOTIFY_GAP_US) delay((NOTIFY_GAP_US - since + 999) / 1000);
    txChar->setValue((uint8_t *)(p + off), len);
    txChar->notify();
    lastNotify = micros();
  }
}

// ------------------------------- line assembly --------------------------------------
static void pushLine(const char *s, size_t len, Transport t) {
  while (len && (s[len - 1] == '\r' || s[len - 1] == ' ')) len--;
  if (!len) return;
  String line;
  line.reserve(len);
  line.concat(s, len);
  // a PC saying hello takes the link, unless that's over Bluetooth while a wired link is live
  bool wiredLive = (active == LINK_USB || active == LINK_UART) && millis() - lastRx < SILENT_MS;
  if (line.startsWith("HELLO") && !(t == LINK_BLE && wiredLive)) active = t;
  if (active == LINK_NONE) active = t;
  if (t == active) lastRx = millis();
  int n = (qh + 1) % QN;
  if (n == qt) return;                       // queue full: drop
  inQ[qh] = line;
  qh = n;
}

static void feed(LineBuf &lb, int c, Transport t) {
  if (c == '\n') {
    if (!lb.overflow) pushLine(lb.buf, lb.len, t);
    lb.len = 0; lb.overflow = false;
    return;
  }
  if (lb.len < LINK_LINE_MAX - 1) lb.buf[lb.len++] = (char)c;
  else lb.overflow = true;
}

void begin() {
  for (LineBuf *lb : {&lbUsb, &lbUart, &lbBle}) lb->buf = (char *)ps_malloc(LINK_LINE_MAX);
  // The USB port drops what doesn't fit in its receive buffer while the loop is busy; the PC app
  // sends big lines (a song cover is ~21 KB) in paced pieces, so 16 KB is plenty. These come out
  // of internal RAM, which Wi-Fi, Bluetooth and TLS (the update check) need too: 0.4.3's 32 KB +
  // 4 KB left too little for TLS ("GitHub said -1").
  Serial.setRxBufferSize(16384);
  Serial.setTxBufferSize(1024);
  Serial.begin(115200);                       // USB port of the ESP32-S3 (baud rate doesn't matter)
  Serial0.setRxBufferSize(16384);
  Serial0.begin(921600);                      // the board's USB-serial chip port
  if (settings.bleEnabled) startBle();
}

void poll() {
  int budget = 20000;                          // don't hog the loop when an icon arrives
  while (Serial.available() && budget--) feed(lbUsb, Serial.read(), LINK_USB);
  while (Serial0.available() && budget--) feed(lbUart, Serial0.read(), LINK_UART);
  if (bleIn) {
    uint8_t tmp[256];
    size_t n;
    while ((n = xStreamBufferReceive(bleIn, tmp, sizeof tmp, 0)) > 0)
      for (size_t i = 0; i < n; i++) {
        // reached a place noted by the Bluetooth task (a mark at or before this byte)
        while (markTail != markHead && (int32_t)(markAt[markTail] - bleReadBytes) <= 0) {
          if (markNew[markTail]) { lbBle.len = 0; lbBle.overflow = false; }   // new connection: start clean
          else lbBle.overflow = true;          // bytes went missing: throw this line away
          markTail = (markTail + 1) % MARKS;
        }
        feed(lbBle, tmp[i], LINK_BLE);
        bleReadBytes++;
      }
  }
  if (active == LINK_BLE && !bleConn) active = LINK_NONE;
}

bool nextLine(String &line) {
  if (qt == qh) return false;
  line = inQ[qt];
  inQ[qt] = String();
  qt = (qt + 1) % QN;
  return true;
}

void send(const String &line) {
  String l = line + "\n";
  switch (active) {
    case LINK_USB: if (Serial) Serial.print(l); break;
    case LINK_UART: Serial0.print(l); break;
    case LINK_BLE: bleSend(l); break;
    default: break;
  }
}

void sendRaw(const char *data, size_t n) {
  if (active == LINK_USB) { if (Serial) Serial.write((const uint8_t *)data, n); }
  else if (active == LINK_UART) Serial0.write((const uint8_t *)data, n);
}

bool onUsb() { return active == LINK_USB || active == LINK_UART; }

bool connected() { return active != LINK_NONE && millis() - lastRx < SILENT_MS; }
bool usbActive() { return connected() && (active == LINK_USB || active == LINK_UART); }
bool bleConnected() { return bleConn; }
uint32_t bleLost() { return bleLostBytes; }

void setBleEnabled(bool on) {
  settings.bleEnabled = on;
  settings.save();
  if (on) startBle();
  else if (bleStarted) { BLEDevice::stopAdvertising(); if (bleConn && server) server->disconnect(bleConnId); }
}

void startBlePairing() {
  settings.blePeer = "";
  settings.save();
  pairing = true;
  if (!bleStarted) startBle();
  if (bleConn && server) server->disconnect(bleConnId);
  BLEDevice::startAdvertising();
}

}  // namespace PcLink
