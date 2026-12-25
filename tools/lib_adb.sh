#!/usr/bin/env bash

rw_parse_adb_devices() {
  tr -d '\r' | awk '
    NR == 1 {if ($0 != "List of devices attached") exit 1; next}
    NF == 0 {next}
    $2 == "device" {print $1; next}
    $2 ~ /^(offline|unauthorized|authorizing|connecting|recovery|sideload|bootloader|rescue|host|detached)$/ {next}
    $2 == "no" && $3 == "permissions" {next}
    {exit 1}
    END {if (NR == 0) exit 1}
  '
}
