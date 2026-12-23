# End to end: multi-device sync, flapping networks, midnight and DST

M4's hardening (PLAN §6 T3, §9 M4; brief `docs/briefs/m4-h1-hardening.md`). What runs where, what it asserts, the bounds it holds the system to, and what it found.

| Where | What | Tier |
|---|---|---|
| `crates/testkit/tests/flapping.rs` | offline/online flapping against the real server | T1 |
| `crates/testkit/tests/time.rs` | midnight and DST across devices and the server (`IWILLDO_TZ`) | T1 |
| `crates/testkit/tests/desktop.rs` | the GUI and TUI processes plus `iwilldo add` on one replica | T1 |
| `crates/core/tests/data_time.rs` | midnight and DST through the fake shell, timers fired by the wall clock | T1 |
| `crates/core/tests/data_flapping.rs` | the event stream's hint after a failed round | T1 |
| `crates/runtime/src/tests.rs` (`real_timers_follow_the_wall_clock_across_a_sleep`, `manual_timers_fire_when_the_clock_says_so`) | timers across a sleep; manual clocks in a zone | T1 |
| `nix run .#e2e-multi-device` (`nix/e2e.nix`, `crates/testkit/src/bin/iwilldo-e2e`, `shells/android/.../MultiDeviceE2eTest.kt`) | every shell kind on one space | T3 |

## Test support

- **Clocks.** `iwilldo_runtime::ManualClock::in_zone(ms, zone)` answers every `Time::Now` with the zone's offset at that instant (testkit feeds it chrono-tz), so moving the clock across a transition changes the offset as the system clock does. `Runtime::fire_due_timers` fires held timers whose time has come by the clock (`Device::fire_due_timers` repeats until none is due). The server takes a manual clock too (`TestEnv::start_at(clock, |c| c.tz = …)`): its "today" in `IWILLDO_TZ`, its generation and its drift check follow it, while tokens and event streams keep real time, as the issuer does.
- **The network.** Each testkit device reaches the server through its own `proxy::Proxy`. Besides the offline switch it takes `Faults` (refused connections, delayed requests, responses cut after the server handled the request, all drawn from a seeded generator) and counts what goes through (`Stats`: connections, requests by `METHOD /path`, cut responses, the most sync requests at the server at once). It reads HTTP/1.1 framing (`Content-Length`) to do so.
- **Devices.** `TestEnv::device_with(user, name, tweak)` adjusts the runtime's options (a manual clock, real timers) for the device and every later process of it. Helpers: `move_to_day`, `restore` (the trash overlay), `make_template`, `edit_template`, `background`/`foreground`, `fire_timers`, `network()`. `TestEnv::enrol(user, replica, network)` leaves a real binary's profile signed in (its session in the replica's session file, the server override in its prefs; run the binary with `IWILLDO_DEBUG=1`). `snapshot_divergence`/`replica_divergence` compare any replica file with the server, register for register.

## Flapping (T1)

- **16 rounds of weather** (`edits_through_a_flapping_network_arrive_once`): two devices of one user cycle through offline, flaky (30 % refused connections, 40 ms delay, half the responses cut after the server handled the request), online, and every response cut, each round capturing, toggling, renaming, scheduling and trashing its own tasks, syncing and firing its timers. Then the weather clears: they converge; every task is on the server exactly once with its last state; pending is 0 on both; sync requests stay under 8 per round (about 3 in practice: 39–55 over the run).
- **Real timers** (`an_offline_device_backs_off_and_catches_up_when_the_network_returns`): a device editing every half second while offline for 10 s makes 4 connection attempts (the stream's reconnections and one debounced sync); when the network returns its 12 edits are on the server **4.6 s** later (the stream reconnects; see the fix below), not after the 30 s backoff.

## Midnight and DST (T1)

- **Core, fake shell** (`data_time.rs`): timers fire when the wall clock reaches them and every reading carries the zone's offset (Chicago and London, 2027's transitions). A device off the screen (no minute tick, signed out so no periodic sync reads the clock) moves Today at local midnight after a spring-forward night, and never early on the 25-hour day; a week around each transition, on and off the screen: each local date gets its daily and Sunday instances once, the plan's two weeks are fourteen consecutive dates from Monday, the widget title names the day; midnight moves an unfinished task into the overdue group.
- **Devices and the server** (`time.rs`): Chicago's spring-forward weekend with a laptop on the screen and a phone in the background, the server generating in `IWILLDO_TZ`: each midnight moves Today on both; at 23:30 CDT (04:30 UTC the next day) an MCP/REST read generates nothing for the next day; Monday's instance exists once everywhere after all three generate it. London's fall-back night with only the server awake at midnight: a read generates Monday's instance; the device wakes on Monday, syncs, adds no duplicate; a template edit (every 2 days) then generates on the right local dates. A laptop asleep from 23:30 to 07:30 (real timers, window unfocused) moves Today within seconds of waking, with no event.

## Two desktop processes (T1)

`the_gui_the_tui_and_iwilldo_add_share_one_replica`: real timers and the replica watcher, access tokens shorter than the refresh margin (every request refreshes). Captures, a toggle and a rename in either process, and `iwilldo add` from a hotkey, show in the other within **1 s** (worst 18 ms over 18 measurements). No rotated refresh token is presented (dev-oidc's reuse detector stays 0), neither process is signed out, at most one sync request is at the server at a time, and a phone converges with both. (`crates/tui/tests/shared_replica.rs` already covers the real `iwilldo add` binary and the real TUI in a pty against a running runtime: worst 17–20 ms.)

## Multi-device sync (T3)

`nix run .#e2e-multi-device` (also `nix run .#verify-e2e`, after android-test-e2e). One server and dev-oidc (the real code, in process) and five participants on one space:

| Participant | What | How it edits |
|---|---|---|
| `laptop` (alice) | testkit device | the core's events |
| `bob` | testkit device, invited into alice's space | the core's events |
| `tui` (alice) | the real `iwilldo` in a pseudo-terminal | keys: `Ctrl-a`, the name and Enter for its place, `/` search, `space`, `d`, `s` `2` (Tomorrow), `Esc`; its screen is followed by a small terminal emulator |
| `gui` (alice) | the real `iwilldo-desktop` under a private headless sway | real Wayland input through wayvnc: the Add button, its popup and Enter for the place, clicking checkboxes, dragging rows onto a plan day |
| `android` (alice) | the app on the emulator running `MultiDeviceE2eTest` | the core's events, as its screens send them; signs in through the test APK's stand-in browser |

The plan (`crates/testkit/src/bin/iwilldo-e2e/plan.rs`; the Kotlin test carries its part and the final state):

1. Once every participant has joined (the phone's sign-in included: before it, nothing can reach the phone live), everyone creates two tasks scheduled today; the laptop also makes a daily template. Every participant must show every other participant's tasks; the time from the server's receipt to each observer's screen (the TUI's emulated screen, the GUI's painted layout, testkit views, the phone's view model, reported with its clock calibrated) must stay within **3 s**.
2. Everyone edits others' tasks: toggles, moves across days (the TUI's date picker, a GUI drag, drops), trashes, a trash and restore (the phone), and the template's rule (the phone: every 2 days).
3. The server reaches the final state; every host replica (the TUI's and the GUI's read from their files) equals the server's registers with nothing to send; the laptop adds a last task; the phone sees it, syncs, and leaves a copy of its replica (taken with its core closed), which the host pulls (`run-as`) and compares with the server's registers.

Every check prints `::: PASS`/`::: FAIL`; the step ends with `multi-device e2e: N/N checks passed`. It also bounds requests (≤ 150 sync requests and ≤ 60 event streams per participant).

Setup details: the run picks a zone where it is about noon (`Etc/GMT±N`) for the host processes and the emulator (`cmd alarm set-timezone`, restored afterwards), so no participant crosses midnight mid-run. It takes android-test-e2e's lock for the emulator's port, so the two never share an emulator; `IWILLDO_EMULATOR_PORT` picks the emulator (T3's default 5582). The server's and the issuer's ports are `adb reverse`d. Logs, the TUI's raw output and the phone's replica copy go to `target/e2e/multi-device/`.

The Android test skips itself (an assumption) without `multiDevice=1`, so android-test-e2e reports it as skipped (its count goes from 0 skipped to 1); the multi-device step fails unless `am instrument` reports exactly one test run and passed, with no failure, ignored test or failed assumption.

## What it found (fixed, each with a regression test)

1. **A device back online waited out its backoff** (core, `data/sync.rs`). After a failed round the retry waits 30 s doubling to 15 min, and the event stream's reconnection sends heads that aren't past the cursor, so nothing synced until the timer fired. Now any hint after a failed round (offline, a server error, a refused session) starts a round at once, once per backoff period (a flapping link can't turn hints into a loop). Tests: `data_flapping.rs` (3), `flapping.rs` real-timers case (4.6 s instead of > 20 s).
2. **Today moved an hour late after a spring-forward night** (core, `data/lifecycle.rs`), whenever nothing else read the clock (an unfocused window, signed out): the midnight timer was armed by the offset of the last reading. A check now reads the clock two hours before midnight and re-arms it from the fresh offset. Tests: `data_time.rs` (Chicago and London).
3. **A laptop that slept over midnight kept yesterday as Today** (runtime, `time.rs`): timers waited on the monotonic clock, which stops during suspend, so the midnight timer's remaining time ran after waking. Each timer now also has a wall-clock time (the runtime's `Clock`), checked at least every 5 s. Test: `real_timers_follow_the_wall_clock_across_a_sleep` (Today moved 5.0 s after waking).

## Known limits

- The issuer isn't behind the flaky proxy (its URL is the tokens' `iss`), so token refreshes never fail in the flapping tests.
- Labels computed from a past instant (`local_date(model, ms)`: "Deleted 3 days ago") use the current offset; across a DST change one an hour from midnight can name the neighbouring day. The contract carries only the current offset.
- The TUI can't edit a repeat rule yet (its rule dialog only closes), and the GUI's dialogs aren't driven, so the template edit in the T3 run is the phone's; testkit covers template edits in T1.
