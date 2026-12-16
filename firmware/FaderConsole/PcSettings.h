// The console's own settings and screen previews, over the PC link (see docs/protocol.md):
//   GETSET / SET <key> <value>   read and change settings from the PC app
//   GETAREAS                     list Home Assistant areas, so the app can choose which to hide
//   PREVIEW 0|1                  stream what the screens show (USB only)
#pragma once
#include <Arduino.h>

namespace PcSettings {

bool handle(const String &line);   // true if the line was one of ours
void loop();                       // previews, and restarts asked for by a setting

}  // namespace PcSettings
