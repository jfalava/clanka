#!/bin/sh
# The Blood that workspace.blood pins, run in app/: app/blood.sh check, test, or
# build app.main.main -o ../target/debug/clanka-app.
exec env BLOOD_PACKAGE=app "$(dirname "$0")/../cli/blood.sh" "$@"
