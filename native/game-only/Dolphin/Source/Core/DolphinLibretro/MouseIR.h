// Copyright 2026 MultiConsole contributors
// SPDX-License-Identifier: GPL-2.0-or-later
#pragma once

#include <algorithm>
#include <array>
#include <cstdint>

namespace Libretro::Input {
bool ApplyMouseIR(unsigned port, unsigned char* report, unsigned size);
}

namespace Libretro::MouseIR
{
// Coordinates match the remote camera: its image is mirrored horizontally.
inline std::array<std::array<unsigned, 2>, 2> Points(float x, float y)
{
  const unsigned cx = std::clamp<int>(int((1.f - x) * 1023.f), 48, 975);
  const unsigned cy = std::clamp<int>(int(y * 767.f), 0, 767);
  return {{{cx - 48, cy}, {cx + 48, cy}}};
}

// Produce the complete camera payload. Full mode is transmitted in two halves.
inline std::array<std::uint8_t, 36> Encode(unsigned format, bool visible, float x, float y)
{
  std::array<std::uint8_t, 36> data;
  data.fill(0xff);
  if (!visible)
    return data;
  const auto points = Points(x, y);
  if (format == 1) // Basic: two objects per five-byte group.
  {
    data[0] = points[0][0]; data[1] = points[0][1];
    data[2] = ((points[0][0] >> 8) << 4) | ((points[0][1] >> 8) << 6) |
              (points[1][0] >> 8) | ((points[1][1] >> 8) << 2);
    data[3] = points[1][0]; data[4] = points[1][1];
  }
  else // Extended or Full.
  {
    const unsigned stride = format == 2 ? 3 : 9;
    for (unsigned i = 0; i < 2; ++i)
    {
      auto* p = data.data() + i * stride;
      const auto px = points[i][0], py = points[i][1];
      p[0] = px; p[1] = py; p[2] = 8 | ((px >> 8) << 4) | ((py >> 8) << 6);
      if (stride == 9)
      {
        p[3] = (std::max(px, 4u) - 4) >> 3; p[4] = (std::max(py, 4u) - 4) >> 3;
        p[5] = std::min(px + 4, 1023u) >> 3; p[6] = std::min(py + 4, 767u) >> 3; p[7] = 0; p[8] = 160;
      }
    }
  }
  return data;
}
}
