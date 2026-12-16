#include "Ui.h"
#include "Icons.h"
#include <Fonts/FreeSans9pt7b.h>
#include <Fonts/FreeSans12pt7b.h>
#include <Fonts/FreeSansBold9pt7b.h>
#include <Fonts/FreeSansBold12pt7b.h>
#include <Fonts/FreeSansBold18pt7b.h>
#include <Fonts/FreeSans18pt7b.h>
#include <Fonts/FreeSansBold24pt7b.h>

namespace Ui {

static const uint16_t BLACK = 0x0000, WHITE = 0xFFFF;
static const uint16_t GREY = rgb565(0x5A5F66), DARK = rgb565(0x1E2228), MID = rgb565(0x9AA0A6);
static const uint16_t RED = rgb565(0xE5484D), GREEN = rgb565(0x46C46E), AMBER = rgb565(0xF5A623);

// text centred horizontally at baseline y, shortened with ".." if too wide
static void centred(GFXcanvas16 &c, const GFXfont *font, const String &s, int y, uint16_t col, int maxW) {
  c.setFont(font);
  c.setTextColor(col);
  c.setTextSize(1);
  String t = s;
  int16_t x1, y1; uint16_t w, h;
  c.getTextBounds(t, 0, y, &x1, &y1, &w, &h);
  while (t.length() > 1 && w > maxW) {
    t.remove(t.length() - (t.endsWith("..") ? 3 : 1));
    if (!t.endsWith("..")) t += "..";
    c.getTextBounds(t, 0, y, &x1, &y1, &w, &h);
  }
  c.setCursor((c.width() - (int)w) / 2 - x1, y);
  c.print(t);
}

static void drawBulb(GFXcanvas16 &c, int cx, int cy, uint16_t col, bool on) {
  if (on) for (int r = 30; r > 22; r -= 2) c.drawCircle(cx, cy - 4, r, rgb565(0x2A2410));
  c.fillCircle(cx, cy - 6, 18, on ? col : GREY);
  c.fillRoundRect(cx - 9, cy + 8, 18, 10, 2, on ? col : GREY);
  c.fillRect(cx - 7, cy + 20, 14, 3, MID);
  c.fillRect(cx - 7, cy + 25, 14, 3, MID);
  c.fillRoundRect(cx - 4, cy + 29, 8, 3, 1, MID);
}

static void drawSpeaker(GFXcanvas16 &c, int cx, int cy, uint16_t col, bool muted) {
  c.fillRect(cx - 20, cy - 8, 10, 16, col);
  c.fillTriangle(cx - 10, cy - 8, cx + 4, cy - 20, cx + 4, cy + 20, col);
  c.fillTriangle(cx - 10, cy + 8, cx - 10, cy - 8, cx + 4, cy + 20, col);
  if (muted) {
    c.drawLine(cx + 10, cy - 8, cx + 24, cy + 8, RED);
    c.drawLine(cx + 10, cy + 8, cx + 24, cy - 8, RED);
  } else {
    c.drawCircle(cx + 4, cy, 12, col);
    c.drawCircle(cx + 4, cy, 18, col);
    c.fillRect(cx - 16, cy - 22, 20, 44, BLACK);           // keep only the right-hand arcs
    c.fillRect(cx - 20, cy - 8, 10, 16, col);
    c.fillTriangle(cx - 10, cy - 8, cx + 4, cy - 20, cx + 4, cy + 20, col);
    c.fillTriangle(cx - 10, cy + 8, cx - 10, cy - 8, cx + 4, cy + 20, col);
  }
}

static bool mainLocked = false;
void lockMain(bool l) { mainLocked = l; }

void drawChannel(int idx, const Channel &ch) {
  GFXcanvas16 &c = Screens::canvas(idx);
  c.fillScreen(BLACK);
  const int W = Screens::FW;
  uint16_t acc = rgb565(ch.accent);

  if (ch.empty) {
    centred(c, &FreeSans9pt7b, "-", 84, GREY, W - 4);
    Screens::markDirty(idx);
    return;
  }

  // icon / glyph
  bool drewIcon = ch.iconId.length() && Icons::draw(c, ch.iconId, (W - Icons::SIZE) / 2, 6);
  if (!drewIcon) {
    if (ch.glyph == Glyph::Bulb) drawBulb(c, W / 2, 38, acc, !ch.muted);
    else if (ch.glyph == Glyph::Speaker) drawSpeaker(c, W / 2, 38, ch.muted || ch.idle ? GREY : acc, ch.muted);
    else {
      c.fillRoundRect(8, 6, 64, 64, 14, ch.muted || ch.idle ? GREY : acc);
      String l = ch.name.length() ? String((char)toupper(ch.name[0])) : String("?");
      c.setFont(&FreeSansBold18pt7b);
      int16_t x1, y1; uint16_t w, h;
      c.getTextBounds(l, 0, 0, &x1, &y1, &w, &h);
      c.setTextColor(WHITE);
      c.setCursor(40 - (int)w / 2 - x1, 38 + (int)h / 2);
      c.print(l);
    }
  }

  // name, value
  centred(c, &FreeSansBold9pt7b, ch.name, 92, ch.idle ? MID : WHITE, W - 4);
  String val = ch.idle ? String("--") : ch.muted ? (ch.glyph == Glyph::Bulb ? String("OFF") : String("MUTE")) : String(ch.pct) + "%";
  uint16_t valCol = ch.idle ? GREY : ch.muted ? (ch.glyph == Glyph::Bulb ? MID : RED) : WHITE;
  centred(c, &FreeSansBold12pt7b, val, 122, valCol, W - 2);

  // level bar
  c.fillRoundRect(6, 132, W - 12, 10, 5, DARK);
  int fill = ch.idle ? 0 : (W - 12) * ch.pct / 100;
  if (fill > 0) c.fillRoundRect(6, 132, max(fill, 10), 10, 5, ch.muted ? GREY : acc);

  if (ch.note.length()) {
    c.setFont(nullptr);
    c.setTextSize(1);
    c.setTextColor(MID);
    int w = ch.note.length() * 6;
    c.setCursor(max(0, (W - w) / 2), 150);
    c.print(ch.note);
  }
  Screens::markDirty(idx);
}

// main-screen sizes: the 3.5" screen (320x480) gets bigger text than the 3.2" (240x320)
struct MainLayout {
  int header, tsz, titleGap, menuBar, menuBase, rowH, rowBase, lineGap;
  const GFXfont *title, *sub, *info, *menuTitle, *item, *msgTitle, *msgBody;
};
static MainLayout layout() {
  if (Screens::mainLarge())
    return {34, 2, 52, 46, 33, 42, 28, 32, &FreeSansBold24pt7b, &FreeSans18pt7b, &FreeSans12pt7b,
            &FreeSansBold18pt7b, &FreeSans12pt7b, &FreeSansBold18pt7b, &FreeSans12pt7b};
  return {26, 1, 38, 34, 25, 32, 20, 24, &FreeSansBold18pt7b, &FreeSans12pt7b, &FreeSans9pt7b,
          &FreeSansBold12pt7b, &FreeSans9pt7b, &FreeSansBold12pt7b, &FreeSans9pt7b};
}

static void statusDot(GFXcanvas16 &c, int &x, const char *label, bool on, int sz, int header) {
  c.setFont(nullptr);
  c.setTextSize(sz);
  int w = strlen(label) * 6 * sz + 10 + 4 * sz;
  x -= w;
  c.fillCircle(x + 2 + 2 * sz, header / 2, 2 + sz, on ? GREEN : GREY);
  c.setTextColor(on ? WHITE : GREY);
  c.setCursor(x + 6 + 4 * sz, header / 2 - 4 * sz + 1);
  c.print(label);
}

void drawMain(const char *modeName, const String &title, const String &subtitle, const String &info, const Status &st) {
  if (mainLocked) return;
  GFXcanvas16 &c = Screens::canvas(Screens::MAIN);
  c.fillScreen(BLACK);
  const int H = Screens::MH;
  const MainLayout L = layout();
  c.fillRect(0, 0, Screens::MW, L.header, DARK);
  c.setFont(nullptr);
  c.setTextSize(L.tsz);
  c.setTextColor(MID);
  c.setCursor(8, L.header / 2 - 4 * L.tsz + 1);
  c.print(modeName);
  int x = Screens::MW - 4;
  statusDot(c, x, "HA", st.ha, 1, L.header);          // small text, so they fit beside a big mode name
  statusDot(c, x, "WiFi", st.wifi, 1, L.header);
  statusDot(c, x, "BT", st.ble, 1, L.header);
  statusDot(c, x, "USB", st.usb, 1, L.header);

  centred(c, L.title, title, H * 40 / 100, WHITE, Screens::MW - 12);
  centred(c, L.sub, subtitle, H * 40 / 100 + L.titleGap, MID, Screens::MW - 12);
  if (info.length()) centred(c, L.info, info, H - 56 * L.tsz, MID, Screens::MW - 12);
  if (!st.motors) centred(c, L.info, "Motors off - plug in 12 V", H - 20 * L.tsz, AMBER, Screens::MW - 8);
  Screens::markDirty(Screens::MAIN);
}

void drawMenu(const String &title, const String *items, int count, int selected) {
  GFXcanvas16 &c = Screens::canvas(Screens::MAIN);
  c.fillScreen(BLACK);
  const MainLayout L = layout();
  c.fillRect(0, 0, Screens::MW, L.menuBar, DARK);
  centred(c, L.menuTitle, title, L.menuBase, WHITE, Screens::MW - 8);
  const int top = L.menuBar + 6, rowH = L.rowH, visible = (Screens::MH - top) / rowH;   // 8 rows (240x320) / 10 rows (320x480)
  int first = constrain(selected - visible / 2, 0, max(0, count - visible));
  for (int r = 0; r < visible && first + r < count; r++) {
    int i = first + r, y = top + r * rowH;
    if (i == selected) c.fillRoundRect(6, y, Screens::MW - 12, rowH - 4, 6, rgb565(0x2B6CB0));
    c.setFont(L.item);
    c.setTextColor(WHITE);
    c.setCursor(16, y + L.rowBase);
    c.print(items[i]);
  }
  Screens::markDirty(Screens::MAIN);
}

void drawMessage(const String &title, const String &body, int progressPct) {
  GFXcanvas16 &c = Screens::canvas(Screens::MAIN);
  c.fillScreen(BLACK);
  const int H = Screens::MH;
  const MainLayout L = layout();
  centred(c, L.msgTitle, title, H * 30 / 100, WHITE, Screens::MW - 12);
  // body: up to 4 lines split on '\n'
  int y = H * 30 / 100 + L.lineGap + 18, start = 0;
  for (int line = 0; line < 4 && start <= (int)body.length(); line++) {
    int nl = body.indexOf('\n', start);
    String part = body.substring(start, nl < 0 ? body.length() : nl);
    centred(c, L.msgBody, part, y, MID, Screens::MW - 12);
    y += L.lineGap;
    if (nl < 0) break;
    start = nl + 1;
  }
  if (progressPct >= 0) {
    c.drawRoundRect(20, H - 70, Screens::MW - 40, 14, 7, GREY);
    c.fillRoundRect(20, H - 70, (Screens::MW - 40) * constrain(progressPct, 0, 100) / 100, 14, 7, GREEN);
  }
  Screens::markDirty(Screens::MAIN);
}

void drawSmallMessage(int idx, const String &line1, const String &line2) {
  GFXcanvas16 &c = Screens::canvas(idx);
  c.fillScreen(BLACK);
  centred(c, &FreeSans9pt7b, line1, 66, MID, Screens::FW - 4);
  centred(c, &FreeSansBold12pt7b, line2, 98, WHITE, Screens::FW - 2);
  Screens::markDirty(idx);
}

}  // namespace Ui
