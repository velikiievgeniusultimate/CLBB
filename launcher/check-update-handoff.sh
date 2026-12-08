#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --manifest-path launcher/Cargo.toml --locked --offline
fixture=$(mktemp -d /tmp/clbb-handoff-test-XXXXXX)
trap 'rm -rf "$fixture"' EXIT
mkdir -p "$fixture/runtime/bin" "$fixture/state/game"
touch "$fixture/state/game/base.apk"
printf 'v0.1.0-fixture\n' > "$fixture/runtime/VERSION"
cat > "$fixture/runtime/run-mlbb.sh" <<'GAME'
#!/bin/sh
printf '[CLBB_EXIT] update_requested\n'
GAME
cat > "$fixture/runtime/bin/clbb-update-ui" <<'UI'
#!/bin/sh
flock -n "$CLBB_STATE_ROOT/logs/clbb-launch.lock" -c "printf ready > '$CLBB_STATE_ROOT/window-opened'"
UI
chmod +x "$fixture/runtime/run-mlbb.sh" "$fixture/runtime/bin/clbb-update-ui"
env DISPLAY=:fixture CLBB_ROOT="$fixture/runtime" CLBB_STATE_ROOT="$fixture/state" CLBB_MANAGED_INSTALL=1 \
 launcher/target/debug/clbb-launcher
[[ $(cat "$fixture/state/window-opened") == ready && -f "$fixture/state/game/base.apk" ]]
printf '%s\n' 'CLBB_HANDOFF_OK explicit-close,lock-released,updater-started,state-preserved'

# A game-requested restart keeps the same profile locked until desktop close.
cat > "$fixture/runtime/run-mlbb.sh" <<'GAME'
#!/bin/sh
set -eu
test "$CLBB_SUPERVISED_RESTART" = 1
if flock -n "$CLBB_STATE_ROOT/logs/clbb-launch.lock" true; then exit 13; fi
echo "$PPID" >> "$CLBB_STATE_ROOT/starts"
if [ "$(wc -l < "$CLBB_STATE_ROOT/starts")" -lt 3 ]; then exit 75; fi
echo '[CLBB_EXIT] desktop_close'
GAME
env DISPLAY=:fixture CLBB_ROOT="$fixture/runtime" CLBB_STATE_ROOT="$fixture/state" CLBB_MANAGED_INSTALL=1 \
 launcher/target/debug/clbb-launcher
[[ $(sort -u "$fixture/state/starts" | wc -l) == 1 && $(wc -l < "$fixture/state/starts") == 3 ]]
[[ $(rg -l '"restart_requested":true' "$fixture/state/logs" -g 'exit.json' | wc -l) == 2 ]]
printf '%s\n' 'CLBB_RESTART_OK two-restarts,single-supervisor,profile-locked,desktop-close'
