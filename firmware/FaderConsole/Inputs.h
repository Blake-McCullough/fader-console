// Rotary encoder (with push button) and the I2C button board(s)
#pragma once
#include <Arduino.h>

namespace Inputs {

enum class EvType : uint8_t { None, Turn, PressTurn, Click, LongPress, ButtonDown, ButtonUp };
struct Event {
  EvType type = EvType::None;
  int16_t value = 0;      // Turn / PressTurn: detents (+ = clockwise). Button: button number 0..
};

void begin();
void poll();                 // call often from loop()
bool next(Event &ev);        // pop the next input event
int buttonBoards();          // how many MCP23017 button boards were found
bool encoderHeld();          // encoder button currently pressed

}  // namespace Inputs
