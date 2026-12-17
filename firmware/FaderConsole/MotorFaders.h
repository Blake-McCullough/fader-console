// Motorised fader engine (4 faders). Runs in its own task on core 1 at 1 kHz,
// so Wi-Fi, Bluetooth and screen drawing never disturb the motion.
// Motion logic is the tuned glide / settle / park routine from the 2-fader prototype.
#pragma once
#include <Arduino.h>
#include "Config.h"

namespace MotorFaders {

void begin();                      // set up pins + direction chip, start the task (calibrates on boot)
void moveTo(int idx, int pct);     // 0 = bottom, 100 = top; motor releases when it arrives
int position(int idx);             // current position 0..100
bool isBusy(int idx);              // moving under motor control right now
bool motorsPowered();              // false if the 12 V supply is missing (motors can't move)
void recalibrate();                // run the end-stop calibration again (hands off for ~3 s)
bool calibrating();

// fader moved by hand -> event (only when the motor is not driving it)
struct HandMove { uint8_t idx; uint8_t pct; };
bool pollHandMove(HandMove &ev);
uint32_t msSinceHandMove(int idx);

void setLcdReset(bool active);     // the screens' reset line is on the same I/O chip
void setReverse(uint8_t mask);     // bit n: fader n+1's slider reads the other way round (top = low)

}  // namespace MotorFaders
