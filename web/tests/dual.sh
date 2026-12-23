#!/bin/bash
set -eu
exec unshare -Urn sh -ec 'ip link set lo up; exec node tests/gate.cjs --shared'
