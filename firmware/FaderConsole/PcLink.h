// Link to the PC app: USB (either USB-C port) or Bluetooth LE (Nordic UART service).
// Text protocol, one message per line - see docs/protocol.md.
#pragma once
#include <Arduino.h>

namespace PcLink {

void begin();
void poll();                               // read all transports (call from loop)
bool nextLine(String &line);               // next complete line from the PC
void send(const String &line);             // to whichever link the PC is using
void sendRaw(const char *data, size_t n);  // part of a line, USB only (screen previews)
bool onUsb();                              // the PC is using a USB link
bool connected();                          // PC app has talked to us in the last few seconds
bool usbActive();
bool bleConnected();
uint32_t bleLost();                        // bytes the PC wrote over Bluetooth that had no room
void setBleEnabled(bool on);
void startBlePairing();                    // forget the locked PC; the next one to connect is kept

}  // namespace PcLink
