// PC volume controller mode. The PC app decides what each fader controls (master / apps,
// paging, icons); the console shows it, moves the faders, and reports what you do.
#pragma once
#include "Mode.h"
#include "Ui.h"
#include "Config.h"

class VolumeMode : public Mode {
 public:
  const char *title() override { return "PC VOLUME"; }
  void begin() override;
  void enter() override;
  void loop() override;
  void onHandMove(int fader, int pct) override;
  void onTurn(int detents) override;
  void onPressTurn(int detents) override;
  void onClick() override;
  void onButton(int button, bool down) override;
  void redraw() override;
  bool idle() override;

  void onPcLine(const String &line);          // every line from the PC app (even when not active)

 private:
  struct Ch {
    bool assigned = false;
    bool idle = false;                        // set up on the PC, but nothing to control right now
    String name, iconId, note;
    int vol = 0;
    bool muted = false;
    uint32_t colour = 0;
    int pendingSend = -1;                     // fader value waiting to be sent
    uint32_t lastSend = 0;
    uint16_t *art = nullptr;                  // cover art from the PC (64x64, PSRAM), kept until cleared
    bool hasArt = false;
  };
  Ch ch[NUM_FADERS];
  String pageTitle = "PC Volume", pageSub;
  bool lostLink = false;   // the channels were cleared for a silent PC: say hello when it's back
  bool wasConnected = false;
  uint32_t lastActivity = 0;
  String asked;                               // icon ids already requested (comma list)
  bool masterKnown = false;                   // the PC sends MASTER: the main screen is the knob's dial
  String npTitle, npArtist;                   // what the PC is playing (NOW), for the main screen
  uint16_t *npArt = nullptr;                  // its cover (NOWART), up to 128x128, PSRAM
  int npSize = 0;
  int masterVol = 0;
  bool masterMuted = false;

  void drawFader(int i);
  void drawMainScreen();
  void follow(int i);                         // move fader i to the PC's volume
  void handleIcon(const String &args);
  void handleArt(int n, const String &args);
  void handleNowArt(const String &args);
  void clearNowPlaying();
};

extern VolumeMode volumeMode;
Ui::Status consoleStatus();                   // implemented in FaderConsole.ino
