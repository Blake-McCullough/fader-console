#include "I2CBus.h"
#include "Config.h"

static SemaphoreHandle_t busMutex;

namespace I2CBus {

void begin() {
  busMutex = xSemaphoreCreateRecursiveMutex();
  Wire.begin(PIN_SDA, PIN_SCL, 400000);
  Wire.setTimeOut(20);
}

void lock() { xSemaphoreTakeRecursive(busMutex, portMAX_DELAY); }
void unlock() { xSemaphoreGiveRecursive(busMutex); }

bool writeReg(uint8_t addr, uint8_t reg, uint8_t value) {
  lock();
  Wire.beginTransmission(addr);
  Wire.write(reg);
  Wire.write(value);
  bool ok = Wire.endTransmission() == 0;
  unlock();
  return ok;
}

bool writeReg16(uint8_t addr, uint8_t reg, uint16_t value) {
  lock();
  Wire.beginTransmission(addr);
  Wire.write(reg);
  Wire.write(value & 0xFF);
  Wire.write(value >> 8);
  bool ok = Wire.endTransmission() == 0;
  unlock();
  return ok;
}

bool readReg16(uint8_t addr, uint8_t reg, uint16_t &value) {
  lock();
  Wire.beginTransmission(addr);
  Wire.write(reg);
  bool ok = Wire.endTransmission(false) == 0 && Wire.requestFrom(addr, (uint8_t)2) == 2;
  if (ok) {
    uint8_t lo = Wire.read(), hi = Wire.read();
    value = lo | (hi << 8);
  }
  unlock();
  return ok;
}

bool present(uint8_t addr) {
  lock();
  Wire.beginTransmission(addr);
  bool ok = Wire.endTransmission() == 0;
  unlock();
  return ok;
}

}  // namespace I2CBus
