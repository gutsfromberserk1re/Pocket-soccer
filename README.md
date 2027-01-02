# Pocket Soccer (first playable slice)

Run (Windows, Linux, macOS): `cargo run --release`

Menu: 1/Enter play, 2 quick match (skeleton), 3 difficulty.

Keys (pad): arrows move (stick), S pass / hold to press (A/Cross), D long ball / slide (B/Circle),
W through ball (Y/Triangle), A hold and release to shoot (X/Square), Q switch (LB), E sprint (RB),
P pause (Start), Esc menu (Select). Linux builds need libudev-dev.

On screen: PASS (tap pass, swipe up through ball, swipe sideways long ball), SHOOT (hold for power,
swipe on release to curl), SPRINT. Defending: PRESS (hold; tap switches), TACKLE (swipe slides).
Keyboard curl: hold Z (R2) while releasing A. Menu 4 changes your username.

LAN: Multiplayer and Tournament find other players on the same network (allow UDP 47777-47784
through the firewall). The inviting player hosts, so the tournament ends if the host leaves.
Elo (start 1000, K=32) changes only for matches against people.

Android: push to GitHub, then download the `pocket-soccer-android` artifact from the Actions run.
It is a debug-signed APK for 64-bit ARM phones (Android 8+). iOS is not set up.

If the game will not open, send `pocket-soccer-log.txt` (and `.old.txt`):
desktop: next to the program, or in the temp folder if that is read-only.
Android: Android/data/com.pocketsoccer.game/files/ (easiest to reach over USB).
