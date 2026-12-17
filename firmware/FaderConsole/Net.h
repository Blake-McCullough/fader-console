// Wi-Fi, the setup web page, and name lookup for ".local" addresses.
//  - No Wi-Fi saved (or it can't connect): the console makes its own network "Fader Console Setup";
//    join it on your phone and the setup page opens (or browse to http://192.168.4.1).
//  - On your Wi-Fi: the same page is at http://fader-console.local (or the console's IP address).
#pragma once
#include <Arduino.h>

namespace Net {
void begin();
void loop();
bool wifiConnected();
bool setupNetworkActive();
String ip();
String setupNetworkName();
void reconnect();                     // join the saved Wi-Fi again (after it was changed)
String resolve(const String &host);   // "homeassistant.local" -> IP text (other names unchanged)
}
