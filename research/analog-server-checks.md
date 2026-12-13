# Do servers accept walking slower than the reported input?

Question: when a gamepad stick is tilted partway, the client walks slower than full speed while still reporting movement keys as booleans. Will servers accept that, on the protocol versions the client joins?

Status legend: **Verified** = read in a primary source (URL given). **Unverified** = inferred or from memory; marked as such.

## Short answer

- Since 1.21.2 the client reports only seven booleans. No analog magnitude exists in the protocol, so "slower than keys imply" cannot be expressed; the server sees only positions.
- Vanilla and Paper check only an upper bound on speed. No lower bound was found.
- Prediction anticheats (Grim) are the risk. Grim simulates the movement from the reported keys, and for 1.21.2+ clients it collapses its search to exactly the reported keys. Slower-than-possible movement is therefore a prediction mismatch. A Grim "Simulation" false positive was reported for Controlify and closed as not planned.
- Controlify's own docs say anticheats reject analog movement, and it defaults to keyboard-like (full speed) input on servers, with a local whitelist for analog. No kick report specific to slow walking was found; the one kick report (Vulcan) is about aiming.

## 1. What the packets carry

**Verified.** Serverbound `player_input` (Play, ID 0x2B in protocol 777) has one field, `Flags`, an Unsigned Byte bitmask: 0x01 Forward, 0x02 Backward, 0x04 Left, 0x08 Right, 0x10 Jump, 0x20 Sneak, 0x40 Sprint. The wiki says it is sent "whenever certain keys are pressed or released", each flag reflects the raw key state (Sprint is set even if the player cannot sprint), the vanilla server uses it for minecart controls, the `entity_properties` predicate and sneaking, and sprinting still goes through Player Command (`player_command`, 0x2A, action 1 start sprinting / 2 stop sprinting).
Source: https://minecraft.wiki/w/Java_Edition_protocol/Packets

**Verified.** The same packet was ID 0x28 in 1.21.2 to 1.21.3 (packet ID reference repo, and the Go 1.21.2 serverbound package map it as `player_input`):
https://github.com/xKumorio/Minecraft-Packet-ID-Reference
https://pkg.go.dev/github.com/reallyoldfogie/mc-protocol-go/data/1.21.2/play/serverbound

**Verified.** In the server code the packet is a record around an `Input` of seven booleans (forward, backward, left, right, jump, shift, sprint), written as one byte:
https://github.com/dmulloy2/ProtocolLib/issues/3346

**Older versions.** Verified in part: before the Input record, ProtocolLib's `STEER_VEHICLE` type wrapped `ServerboundPlayerInputPacket` with `zza`/`xxa` floats plus jumping (https://github.com/dmulloy2/ProtocolLib/issues/2843, as summarised by search; the issue body was not opened). Protocol 315 lists a serverbound "Steer Vehicle" packet, ID 21 (https://soupply.github.io/protocol/java315/serverbound.html, search snippet only). That packet is for vehicles (the wiki's current text ties steering to minecart controls), so on foot the old protocol carried no key state at all.
**Unverified:** the exact versions at which Steer Vehicle became Player Input and at which the Sneak/Sprint flags were added to it. The minecraft.wiki Protocol History page returned 404 from the fetch tool; read it by hand (the page for protocol 768 and later). Likewise, that older clients send sneak through Player Command (start/stop sneaking) is from memory, not read.

**Consequence for torch-client.** Any version: on-foot movement reaches the server as Player Position (and rotation) packets. From 1.21.2 on, the booleans are sent in addition. An analog walk is not representable in the key packet; it shows up only as shorter position deltas.

## 2. Vanilla and Paper movement checks

**Verified (secondary but code-quoting).** Vanilla `ServerGamePacketListenerImpl.handleMovePlayer`:
- "moved too quickly": compares squared displacement against `max(100, (multiplier * deltaPackets * speed)^2)` (300 while gliding); exceeding it teleports the player back. Paper exposes `movedTooQuicklyMultiplier`: https://github.com/PaperMC/Paper/issues/14584
- "moved wrongly": after collision, a post-move discrepancy above 0.0625 (squared) teleports back; Spigot made both thresholds configurable (`moved-too-quickly-threshold` 100.0, `moved-wrongly-threshold` 0.0625): https://github.com/maximvarentsov/Spigot/blob/master/CraftBukkit-Patches/0160-Make-moved-too-quickly-limit-configurable.patch

Both are upper bounds on how far or how wrongly a player moved. Nothing read compares the move against the reported keys or sets a minimum speed, so slow walking passes vanilla and stock Paper. Caveat: I did not read Mojang's source directly (the audit and patch pages above quote it); and 1.21.2+ vanilla may have changed this method, **unverified**.

## 3. Anticheats

### Grim (prediction)

**Verified, source.** `PredictionEngine` (Grim 2.0 branch, `loopVectors`): for clients that report input (`supportsEndTickPreVia`, i.e. 1.21.2+), forward/strafe bounds are set to 0, then moved by the reported `knownInput` (forward, backward, left, right), so only the reported key combination is simulated. For older clients it loops every combination of strafe and forward in {-1, 0, 1} (plus sprint, item-use and slow-movement toggles). It picks the candidate closest to actual movement (`distanceSquared`), exits early under 1e-5 squared, and treats movement components under 0.003 (0.005 on 1.8) as zero. Fractional inputs are never tried; leftover mismatch is absorbed by the uncertainty box.
https://raw.githubusercontent.com/GrimAnticheat/Grim/2.0/common/src/main/java/ac/grim/grimac/predictionengine/predictions/PredictionEngine.java

Reading (inference, **unverified** by test): a partial-tilt walk is slower than any candidate Grim simulates. On 1.21.2+ there is exactly one candidate, so the gap is the full difference between full speed and the walked speed. Whether that gap crosses Grim's flag/setback threshold depends on handlers not read here (the code sits in the Simulation check and `UncertaintyHandler`). A real test against a Grim server is needed.

**Verified, report.** "False positive for Controlify Mod": Grim 2.3.64 on Paper 1.20.6, controller via Controlify, "Move around", "Simulation false positive". The only reply was "Enable Keyboard-like Movement in the settings of Controlify"; closed as not planned the next day. The thread does not say why.
https://github.com/GrimAnticheat/Grim/issues/1573

### Vulcan

**Verified, report.** Controlify issue 686: a user was kicked for "unfair advantage" on several Vulcan servers while using Controlify (MC 1.21, Controlify 2.4.2). The reporter blames aim being read as aim assist; the maintainer asks whether that is known or a guess, says a controller "produces very linear predictable movement like an aim assist would", and says that if it is movement, keyboard-like movement fixes it. Open, no confirmed cause. This is about aiming, not about slow walking.
https://github.com/isXander/Controlify/issues/686

### NoCheatPlus

No NCP source or documentation about analog or sub-maximum walking speed was found. **Unverified / no data.** NCP's speed checks are, from general knowledge, upper-bound checks; this was not checked against source.

### Hypixel Watchdog (forum opinion only)

2020 forum thread about a controller mod with analog movement: one reply says moving slower than walking/sprinting "sends irregular packets and will likely set flags for watchdog"; the poster reports a test on a 1.8.9 practice server that "doesn't set flags by their anticheat". No staff answer. Opinions, not evidence.
https://hypixel.net/threads/analog-movement-in-controller-mod-is-it-bannable.2950239/

### Other

Searches returned several pages from a "horizon-rust" repository that discuss analog movement and server prediction. They are not a Minecraft server or anticheat primary source, I did not open them, and they are not relied on.

## 4. What Controlify does about it

**Verified.** Official docs: "Stick movement defaults to keyboard-like WASD input on servers because some anti-cheat systems reject analogue movement." Servers can allow full analog input, and trusted servers can be added to a local whitelist. https://controlify.isxander.dev/

**Verified.** Servers can force keyboard-like movement by sending a message on channel `controlify:server_policy` containing the UTF string `keyboardLikeMovement` and `true` (beta 22, after a request to fix "false" flags on movement-sensitive anticheats; the request links the Grim issue above). A search summary says the policy was later inverted so analog is allowed by default in Controlify 3.1.0; the payload may have changed (**unverified**, not read from the changelog). https://github.com/isXander/Controlify/issues/366

**Verified.** Controlify issue 115 (1.4.4, MC 1.20): on a server the character "only twitches" with the stick; the maintainer's guess is "an anti-cheat issue", fix keyboard-like movement. No server or anticheat named; outcome not confirmed. https://github.com/isXander/Controlify/issues/115

So the one established precedent for analog stick walking is to avoid it on servers by default. No report found of a kick or ban for slow walking itself; reports are setbacks/false flags (Grim) and one aim-related kick (Vulcan).

## 5. Implications for the design (ticket 36)

- Safe baseline on every version: report full-speed booleans and walk at keyboard speed on servers; this is what Controlify chose.
- Analog is plausible on vanilla/Paper without a prediction anticheat (upper-bound checks only), but cannot be known client-side. A per-server opt-in (as Controlify's whitelist) matches the observed behavior.
- 1.21.2+ is the riskier range for Grim-style anticheats, since the reported booleans exactly fix what they simulate; older versions give them the full -1/0/1 grid, still without fractions.
- A hybrid would be to quantize the stick to the keyboard speeds. That needs a speed Grim can reproduce (sneak speed, walk speed); untested.

## Open items

- Test partial-speed walking on a Grim server on 1.21.2+ and on 1.20.x; record whether Simulation flags or setbacks happen.
- Read the minecraft.wiki Protocol History for the 1.21.2 change and the sneak/sprint flags.
- Read NoCheatPlus's moving-check source for a lower speed bound.
