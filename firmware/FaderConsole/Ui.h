// Shared screen layouts used by both modes
#pragma once
#include <Arduino.h>
#include "Screens.h"

namespace Ui {

enum class Glyph : uint8_t { None, Bulb, Speaker, Letter };

struct Channel {
  bool empty = true;          // nothing assigned to this fader
  bool idle = false;          // set up, but nothing to control right now (e.g. no game running)
  String name;
  String iconId;              // app icon (PC mode), drawn if we have it
  const uint16_t *art = nullptr;   // 64x64 picture that replaces the icon, e.g. the song's cover
  Glyph glyph = Glyph::Letter;
  uint8_t pct = 0;
  bool muted = false;         // PC: muted, Home: light off
  uint32_t accent = 0x3DA5FF; // glyph colour
  String note;                // small text at the bottom
};

struct Status {
  bool usb = false, ble = false, wifi = false, ha = false, motors = true;
};

void lockMain(bool locked);   // while a menu is open, modes can't draw over it
void drawChannel(int idx, const Channel &ch);
void drawMain(const char *modeName, const String &title, const String &subtitle, const String &info, const Status &st);
// what the PC is playing, for the main screen (NOW / NOWART)
struct NowPlaying {
  String title, artist;
  const uint16_t *art = nullptr;   // size x size RGB565, or none
  int size = 0;
  bool any() const { return title.length() || art; }
};

// main screen as the master volume dial (the knob): a ring with the level, the page above it.
// With something playing, its cover sits in the ring, the level in the ring's opening, and the
// song and artist under it.
void drawMaster(const char *modeName, int pct, bool muted, const String &title, const String &subtitle,
                const String &info, const Status &st, const NowPlaying *np = nullptr);
void drawMenu(const String &title, const String *items, int count, int selected);
void drawMessage(const String &title, const String &body, int progressPct = -1);
void drawSmallMessage(int idx, const String &line1, const String &line2);   // on a fader screen

}  // namespace Ui
