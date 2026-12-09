// Small WebSocket client (text frames) with no message-size limit: messages are
// collected in PSRAM, so large Home Assistant replies are fine.
#pragma once
#include <Arduino.h>
#include <NetworkClient.h>
#include <NetworkClientSecure.h>
#include <functional>

class WsClient {
 public:
  using MessageFn = std::function<void(const char *data, size_t len)>;

  bool connect(const String &host, uint16_t port, const String &path, bool secure);
  void close();
  bool connected();
  bool sendText(const String &text);
  void poll();                       // call often; delivers complete messages to onMessage
  void onMessage(MessageFn fn) { cb = fn; }

 private:
  NetworkClient plain;
  NetworkClientSecure tls;
  Client *cl = nullptr;
  bool open = false;
  MessageFn cb;

  // receive state machine
  uint8_t hdr[14];
  size_t hdrLen = 0, hdrNeed = 2;
  uint64_t payLen = 0, payGot = 0;
  uint8_t opcode = 0, msgOpcode = 0;
  bool fin = false, inPayload = false;
  char *msg = nullptr;
  size_t msgLen = 0, msgCap = 0;
  uint8_t ctrl[126];
  size_t ctrlLen = 0;

  bool sendFrame(uint8_t op, const uint8_t *data, size_t len);
  bool appendMsg(const uint8_t *data, size_t len);
  void resetRx();
};
