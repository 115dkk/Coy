#!/usr/bin/env bash
# Installs packages on a Linux runner: apt-install.sh <package>...
#
# A mirror that takes the connection and then sends nothing kept a job for its whole hour (2026-12-28), and the steps that tried three
# times never came to their second attempt. So each call has a limit here.
set -euo pipefail

apt() {
  local limit="$1"
  shift
  sudo timeout -k 10 "$limit" apt-get -o Acquire::Retries=2 -o Acquire::http::Timeout=30 -o Acquire::https::Timeout=30 "$@"
}

for attempt in 1 2 3; do
  if apt 120 update -qq && apt 300 install -y -qq --no-install-recommends "$@"; then
    exit 0
  fi
  echo "apt-get failed (attempt $attempt of 3)" >&2
  sleep $((attempt * 10))
done
exit 1
