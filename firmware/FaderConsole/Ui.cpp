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

// width of `s` in a GFX font, with `track` extra pixels between letters (negative: tighter)
static int textWidth(const GFXfont *f, const String &s, int track) {
  int w = 0;
  for (size_t i = 0; i < s.length(); i++) {
    uint8_t ch = s[i];
    if (ch < f->first || ch > f->last) continue;
    w += f->glyph[ch - f->first].xAdvance + (i ? track : 0);
  }
  return w;
}

// `s` from x at baseline y, `track` pixels between letters
static void drawTracked(GFXcanvas16 &c, const GFXfont *f, const String &s, int x, int y, int track) {
  c.setFont(f);
  for (size_t i = 0; i < s.length(); i++) {
    uint8_t ch = s[i];
    if (ch < f->first || ch > f->last) continue;
    c.setCursor(x, y);
    c.write(ch);
    x += f->glyph[ch - f->first].xAdvance + track;
  }
}

// text centred horizontally at baseline y. Too wide: letters 1 px closer, then the `narrower`
// font if there is one, then shortened with "..". Never wrapped onto a second line.
static void centred(GFXcanvas16 &c, const GFXfont *font, const String &s, int y, uint16_t col, int maxW,
                    const GFXfont *narrower = nullptr) {
  c.setTextWrap(false);
  c.setTextColor(col);
  c.setTextSize(1);
  struct Try { const GFXfont *f; int track; };
  const Try tries[] = {{font, 0}, {font, -1}, {narrower, 0}, {narrower, -1}};
  for (const Try &t : tries) {
    if (t.f && textWidth(t.f, s, t.track) <= maxW) {
      drawTracked(c, t.f, s, (c.width() - textWidth(t.f, s, t.track)) / 2, y, t.track);
      return;
    }
  }
  const GFXfont *f = narrower ? narrower : font;
  String t = s;
  while (t.length() > 1 && textWidth(f, t, -1) > maxW) {
    t.remove(t.length() - (t.endsWith("..") ? 3 : 1));
    if (!t.endsWith("..")) t += "..";
  }
  drawTracked(c, f, t, (c.width() - textWidth(f, t, -1)) / 2, y, -1);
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

// big number with a small "%" after it, centred at baseline y; falls back to one smaller font
static void bigPercent(GFXcanvas16 &c, int pct, int y, uint16_t col) {
  const int W = c.width();
  String num(pct);
  int16_t x1, y1, x2, y2; uint16_t w1, h1, w2, h2;
  c.setTextSize(1);
  c.setFont(&FreeSansBold18pt7b);
  c.getTextBounds(num, 0, y, &x1, &y1, &w1, &h1);
  c.setFont(&FreeSansBold9pt7b);
  c.getTextBounds("%", 0, y, &x2, &y2, &w2, &h2);
  int total = w1 + 2 + w2;
  if (total > W - 2) { centred(c, &FreeSansBold12pt7b, num + "%", y, col, W - 2); return; }
  int x = (W - total) / 2;
  c.setTextColor(col);
  c.setFont(&FreeSansBold18pt7b);
  c.setCursor(x - x1, y);
  c.print(num);
  c.setFont(&FreeSansBold9pt7b);
  c.setCursor(x + w1 + 2 - x2, y);
  c.print("%");
}

// fader screen (80x160): the icon (or the song's cover), the level, then the name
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

  // picture: cover art, else the app icon, else a glyph
  const int px = (W - Icons::SIZE) / 2, py = 8;
  bool drew = false;
  if (ch.art) { c.drawRGBBitmap(px, py, ch.art, Icons::SIZE, Icons::SIZE); drew = true; }
  else if (ch.iconId.length()) drew = Icons::draw(c, ch.iconId, px, py);
  if (!drew) {
    if (ch.glyph == Glyph::Bulb) drawBulb(c, W / 2, py + 32, acc, !ch.muted);
    else if (ch.glyph == Glyph::Speaker) drawSpeaker(c, W / 2, py + 32, ch.muted || ch.idle ? GREY : acc, ch.muted);
    else {
      c.fillRoundRect(px, py, Icons::SIZE, Icons::SIZE, 14, ch.muted || ch.idle ? GREY : acc);
      String l = ch.name.length() ? String((char)toupper(ch.name[0])) : String("?");
      c.setFont(&FreeSansBold18pt7b);
      int16_t x1, y1; uint16_t w, h;
      c.getTextBounds(l, 0, 0, &x1, &y1, &w, &h);
      c.setTextColor(WHITE);
      c.setCursor(W / 2 - (int)w / 2 - x1, py + 32 + (int)h / 2);
      c.print(l);
    }
  }

  // level (or MUTE / OFF / --), then the name
  const int valY = 110;
  if (ch.idle) centred(c, &FreeSansBold12pt7b, "--", valY, GREY, W - 2);
  else if (ch.muted) centred(c, &FreeSansBold12pt7b, ch.glyph == Glyph::Bulb ? "OFF" : "MUTE", valY, ch.glyph == Glyph::Bulb ? MID : RED, W - 2);
  else bigPercent(c, ch.pct, valY, WHITE);
  centred(c, &FreeSansBold9pt7b, ch.name, 134, ch.idle ? MID : WHITE, W - 2, &FreeSans9pt7b);

  if (ch.note.length()) {
    String note = ch.note;
    const int maxChars = W / 6;
    if ((int)note.length() > maxChars) note = note.substring(0, maxChars - 2) + "..";
    c.setTextWrap(false);
    c.setFont(nullptr);
    c.setTextSize(1);
    c.setTextColor(MID);
    int w = note.length() * 6;
    c.setCursor(max(0, (W - w) / 2), 146);
    c.print(note);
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

// a thick arc: 270 degrees from bottom-left, clockwise, `frac` of it filled
static void ring(GFXcanvas16 &c, int cx, int cy, int r, int t, float frac, uint16_t track, uint16_t fill) {
  const float a0 = 135.0f, sweep = 270.0f, step = 1.2f;
  float aEnd = a0 + sweep * constrain(frac, 0.0f, 1.0f);
  for (float a = a0; a <= a0 + sweep; a += step) {
    float rad = a * DEG_TO_RAD;
    c.fillCircle(cx + lroundf(r * cosf(rad)), cy + lroundf(r * sinf(rad)), t / 2, a <= aEnd && frac > 0 ? fill : track);
  }
}

void drawMaster(const char *modeName, int pct, bool muted, const String &title, const String &subtitle,
                const String &info, const Status &st, const NowPlaying *np) {
  const bool playing = np && np->any();
  if (mainLocked) return;
  GFXcanvas16 &c = Screens::canvas(Screens::MAIN);
  c.fillScreen(BLACK);
  const int W = Screens::MW, H = Screens::MH;
  const bool big = Screens::mainLarge();
  const MainLayout L = layout();
  c.fillRect(0, 0, W, L.header, DARK);
  c.setFont(nullptr);
  c.setTextSize(L.tsz);
  c.setTextColor(MID);
  c.setCursor(8, L.header / 2 - 4 * L.tsz + 1);
  c.print(modeName);
  int x = W - 4;
  statusDot(c, x, "HA", st.ha, 1, L.header);
  statusDot(c, x, "WiFi", st.wifi, 1, L.header);
  statusDot(c, x, "BT", st.ble, 1, L.header);
  statusDot(c, x, "USB", st.usb, 1, L.header);

  // the page you're on (press and turn the knob to change it)
  const int titleY = L.header + (big ? 44 : 30);
  centred(c, big ? &FreeSansBold18pt7b : &FreeSansBold12pt7b, title, titleY, WHITE, W - 12);
  if (subtitle.length()) centred(c, L.info, subtitle, titleY + (big ? 30 : 20), MID, W - 12);

  // master volume ring (the knob)
  const int cx = W / 2, cy = H * (big ? 56 : 58) / 100, r = big ? 106 : 76, t = big ? 18 : 14;
  uint16_t accent = rgb565(0x3DA5FF);
  ring(c, cx, cy, r, t, pct / 100.0f, DARK, muted ? GREY : accent);
  String level = muted ? String("MUTE") : String(pct) + "%";
  if (playing && np->art && np->size > 0) {
    // the cover inside the ring (shrunk to fit if it's bigger), the level in the ring's opening
    const int fit = (int)((r - t / 2 - 4) * 1.414f) & ~1;
    const int s = min(np->size, fit);
    const int x0 = cx - s / 2, y0 = cy - s / 2;
    if (s == np->size) c.drawRGBBitmap(x0, y0, np->art, s, s);
    else
      for (int y = 0; y < s; y++)
        for (int x = 0; x < s; x++) c.drawPixel(x0 + x, y0 + y, np->art[(y * np->size / s) * np->size + x * np->size / s]);
    centred(c, big ? &FreeSansBold12pt7b : &FreeSansBold9pt7b, level, cy + r - (big ? 4 : 2), muted ? RED : WHITE, r);
  } else {
    centred(c, big ? &FreeSansBold24pt7b : &FreeSansBold18pt7b, level, cy + (big ? 12 : 8), muted ? RED : WHITE, 2 * r - t - 8);
    centred(c, L.info, "Master", cy + (big ? 46 : 30), MID, W - 12);
  }

  if (playing) {
    // the song and the artist where the connection line goes (the status dots show the link)
    centred(c, big ? &FreeSansBold12pt7b : &FreeSansBold9pt7b, np->title, H - (big ? 58 : 28), WHITE, W - 12);
    if (!st.motors) centred(c, L.info, "Motors off - plug in 12 V", H - (big ? 30 : 10), AMBER, W - 8);
    else if (np->artist.length()) centred(c, L.info, np->artist, H - (big ? 30 : 10), MID, W - 12);
  } else {
    if (info.length()) centred(c, L.info, info, H - (big ? 60 : 28), MID, W - 12);
    if (!st.motors) centred(c, L.info, "Motors off - plug in 12 V", H - (big ? 24 : 8), AMBER, W - 8);
  }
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
