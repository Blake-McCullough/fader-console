// Firmware updates sent by the PC app over the link (USB): the console doesn't need Wi-Fi or a
// TLS connection to GitHub (which needs internal RAM it may not have), and its settings stay
// (only the spare app slot is written, as for an update over Wi-Fi). See docs/protocol.md.
#pragma once
#include <Arduino.h>

namespace FwUpdate {
bool handle(const String &line);   // FWBEGIN / FWDATA / FWEND / FWABORT; false for other lines
void loop();                       // gives up on an update the PC stopped sending
bool busy();                       // an update is being received
}
