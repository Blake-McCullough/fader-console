// Over-the-air updates from the GitHub repository's releases.
// The release build (GitHub Actions) attaches fader-console-esp32s3.bin to each release;
// the console checks the latest release, and installs it if it's newer than what's running.
#pragma once
#include <Arduino.h>

namespace OtaUpdate {
void loop(bool consoleIdle);          // checks after boot and every 6 hours
bool checkNow(bool install);          // returns true if a newer version exists
String latestVersion();               // "" until checked
String status();
}
