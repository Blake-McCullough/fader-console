// A console mode (PC volume / smart home). Both modes keep running in the background
// (so switching is instant); only the active one drives the faders, screens and LEDs.
#pragma once
#include <Arduino.h>

class Mode {
 public:
  virtual ~Mode() {}
  virtual const char *title() = 0;           // shown in the main screen's top bar
  virtual void begin() {}
  virtual void enter() = 0;                  // became the active mode: move faders, redraw
  virtual void leave() {}
  virtual void loop() = 0;                   // always called (keep connections alive)
  virtual void onHandMove(int fader, int pct) = 0;
  virtual void onTurn(int detents) = 0;
  virtual void onPressTurn(int detents) { onTurn(detents); }   // turned while pressed in
  virtual void onClick() = 0;
  virtual void onButton(int button, bool down) = 0;
  virtual void redraw() = 0;                 // draw all screens + LEDs
  virtual bool idle() { return true; }       // safe to restart for an update
  bool active = false;
};
