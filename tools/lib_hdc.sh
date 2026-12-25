#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT

rw_parse_hdc_targets() {
  awk '
    { sub(/\r$/, "") }
    NF == 0 { next }
    $0 == "[Empty]" { empty++; next }
    /^\[/ { invalid = 1; next }
    { targets[++count] = $0 }
    END {
      if (invalid || empty > 1 || (empty && count) || (!empty && !count)) exit 1
      for (i = 1; i <= count; i++) print targets[i]
    }
  '
}
