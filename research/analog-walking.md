# Analog walking: how Bedrock and Java controller mods turn stick tilt into speed

Date: 2026-12-13. Sources were read at the commits named below. "Unverified" marks a claim no primary source settled.

Pinned source trees:

- Controlify `main` @ `281e687` (2026-12-11): `https://github.com/isXander/Controlify/tree/281e687e91887930db119fcd96e52a363300887b`
- MidnightControls `multiversion` @ `719dfdf` (2026-08-02): `https://github.com/TeamMidnightDust/MidnightControls/tree/719dfdfe9f137b55d7314c9ed87b94c95c170292`

Bedrock is closed source. For Bedrock the best available primary text is the Minecraft Wiki's controller pages (community-maintained, not Mojang). Everything numeric about Bedrock is unverified.

## Summary

| Question | Controlify | MidnightControls | Bedrock |
|---|---|---|---|
| Curve | Linear after a radial deadzone rescale | Effectively quadratic (see below) | Unverified |
| Default deadzone | 0.12 radial | 0.15 radial (config default; a reset routine sets 0.25) | Unverified |
| Sprint | A button action; starting requires forward move value >= 0.8 | A button / toggle, no tilt condition found | Stick click, or a double push forward; no tilt value documented |
| Sneak + partial tilt | Vanilla scales the vector; mod adds nothing | Vanilla scales the vector (mod says so in a comment) | Unverified |
| Direction | Exact stick angle; vector length clipped to 1, not normalised | Exact angle (polar recompute) | Exact angle (wiki) |
| Injection point | `ClientInput.moveVector` set in a custom `ClientInput` | `ClientInput.moveVector` overwritten after `ClientInput.tick()` | n/a |

## Controlify

### Where the analog value enters vanilla

Controlify replaces `LocalPlayer.input` with a `ClientInput` subclass that fills `moveVector` itself, so vanilla's movement code reads a `Vec2` instead of the four key booleans.

- `ControllerPlayerMovement extends ClientInput`; its `tick()` reads `WALK_FORWARD - WALK_BACKWARD` and `WALK_LEFT - WALK_RIGHT` as continuous actions and calls `setMoveVec(forward, left)`, which assigns `this.moveVector = new Vec2(left, forward)`: https://github.com/isXander/Controlify/blob/281e687e91887930db119fcd96e52a363300887b/src/main/java/dev/isxander/controlify/impl/ingame/ControllerPlayerMovement.java#L43-L62
- It also sets the boolean `keyPresses` (`forward`, `left`, ... from the sign of the impulses) so code that reads the booleans still works: same file, L55-L90.
- `updatePlayerInput` installs `new DualInput(new KeyboardInput(options), new ControllerPlayerMovement(...))`. `DualInput` sums the two move vectors per axis and clamps each to [-1, 1], so a keyboard still works while a controller is the active input mode: https://github.com/isXander/Controlify/blob/281e687e91887930db119fcd96e52a363300887b/src/main/java/dev/isxander/controlify/impl/ingame/DualInput.java#L25-L35 and `ControllerPlayerMovement.java#L112-L125`.
- The walk actions use the `continuous` activator: https://github.com/isXander/Controlify/blob/281e687e91887930db119fcd96e52a363300887b/src/main/resources/assets/controlify/controller/activators.json. `ActionState` stores the value as `Math.clamp(value, 0f, 1f)` with no curve: https://github.com/isXander/Controlify/blob/281e687e91887930db119fcd96e52a363300887b/src/main/java/dev/isxander/controlify/impl/action/ActionState.java#L62

### Curve and deadzone

- The deadzone is radial, applied to the stick as a 2D vector, not per axis. Below the deadzone the output is zero. Above it the magnitude is rescaled `(m - dz) / (1 - dz)`, capped at 1, and both axes are scaled by the same factor, so the angle is preserved: https://github.com/isXander/Controlify/blob/281e687e91887930db119fcd96e52a363300887b/src/main/java/dev/isxander/controlify/impl/input/pipeline/DeadzoneStage.java#L99-L135
- The default deadzone is `0.12` (`default_deadzone`): https://github.com/isXander/Controlify/blob/281e687e91887930db119fcd96e52a363300887b/src/main/resources/assets/controlify/controller/default_config.json#L30
- No exponent is applied to walking. The only curve in the input config is `look_curve`, for the camera (`InputConfig.SensitivityConfig`). So walking speed is linear in the rescaled magnitude. This is read from code; the absence of a walk curve is an observation of the files above, not a statement by the author.
- Circle limit: since Minecraft 25w02a vanilla normalises the move vector, which would make every tilt full speed. Controlify instead limits the length to 1 and does not normalise (comment in `ControllerPlayerMovement.setMoveVec`, L96-L110). This is also why direction is not snapped.

### Keyboard-like mode (the opposite choice)

- With `shouldUseKeyboardMovement()` true, each axis is snapped to -1, 0 or 1: `Math.abs(v) >= threshold ? copySign(1, v) : 0`, with `button_activation_threshold` default `0.5`: `ControllerPlayerMovement.java#L48-L53` and https://github.com/isXander/Controlify/blob/281e687e91887930db119fcd96e52a363300887b/src/main/resources/assets/controlify/controller/default_config.json#L60
- That mode is on by default on servers: unset policy returns `!server.isRealm() && whitelist has no match`, so analogue movement needs the server in a whitelist or an `ALLOWED` server policy: https://github.com/isXander/Controlify/blob/281e687e91887930db119fcd96e52a363300887b/src/main/java/dev/isxander/controlify/impl/config/settings/GlobalSettings.java#L96-L109
- Reason given by the author in the UI text: "some anti-cheats do not permit analogue movement": https://github.com/isXander/Controlify/blob/281e687e91887930db119fcd96e52a363300887b/src/main/resources/assets/controlify/lang/en_us.json (keys `controlify.gui.keyboard_movement.tooltip`, `controlify.toast.new_server.description`).

### Sprint

- Controlify's sprint is a button action (`SPRINT`, `TOGGLE_SPRINT`) that only sets `keyPresses.sprint`. There is no "tilt to sprint": `ControllerPlayerMovement.java#L83-L90`.
- Tilt matters through a patch to `LocalPlayer.canStartSprinting` and the double-tap sprint check in `aiStep`. When analogue movement is active, "has forward impulse" is replaced by `moveVector.y >= 0.8f`. The class comment says vanilla before 1.21.5 required `>= 0.8` to sprint and 1.21.5 removed it because keyboard players only ever send 0 or 1; Controlify restores it so creeping with toggle sprint on does not start a sprint: https://github.com/isXander/Controlify/blob/281e687e91887930db119fcd96e52a363300887b/src/main/java/dev/isxander/controlify/mixins/feature/patches/sprintfix/LocalPlayerMixin.java#L23-L66
- What stops a sprint: Controlify adds no stop rule. The vanilla rules apply; the vanilla Java source is Mojang's and not public, so the exact 1.21.5+ stop condition is unverified here. The Minecraft Wiki lists the stops (hit a wall, block, attack, hunger at 6 or below, eating): https://minecraft.wiki/w/Sprinting . It has nothing on a forward-impulse value.
- A Controlify release note says "sprint not working" was fixed in 2.0.0-beta.18 (search-result summary of https://github.com/isXander/Controlify/releases; the page itself was not opened).

### Sneak with partial tilt

Controlify has no sneak-scaling code; `shiftKeyDown` is set from the sneak action only (`ControllerPlayerMovement.java#L71-L81`). Scaling of the vector while sneaking is done by vanilla (`LocalPlayer.modifyInput`), so a half tilt while sneaking gives roughly half of sneak speed. That follows from MidnightControls' comment quoted below; I did not read vanilla's source. Unverified in vanilla itself.

### Server-side trouble

- Issue #366: analogue movement made movement-sensitive anti-cheats flag players. It linked a Grim report (`GrimAnticheat/Grim#1573`). The maintainer added a server policy on 2025-01-13 (beta 22): a plugin message on channel `controlify:server_policy` with a UTF key (`keyboardLikeMovement`) and a boolean: https://github.com/isXander/Controlify/issues/366
- The policy enum has `ANALOGUE_MOVEMENT("analogueMovement", true)`: https://github.com/isXander/Controlify/blob/281e687e91887930db119fcd96e52a363300887b/src/main/java/dev/isxander/controlify/impl/server/ServerPolicies.java#L13-L16

## MidnightControls

### Where the analog value enters vanilla

- A mixin on `LocalPlayer.aiStep` runs `MovementHandler.applyMovement` right after `ClientInput.tick()`: https://github.com/TeamMidnightDust/MidnightControls/blob/719dfdfe9f137b55d7314c9ed87b94c95c170292/src/main/java/eu/midnightdust/midnightcontrols/client/mixin/ClientPlayerEntityMixin.java#L76-L79
- `applyMovement` overwrites `keyPresses` with the four booleans and writes `moveVector` through an accessor mixin (`InputAccessor.setMoveVector`): https://github.com/TeamMidnightDust/MidnightControls/blob/719dfdfe9f137b55d7314c9ed87b94c95c170292/src/main/java/eu/midnightdust/midnightcontrols/client/controller/MovementHandler.java#L49-L60
- Direction is the exact stick angle, since `polarUtil.calculate(sideways, forward, ...)` rebuilds x and y from the angle (below). When analog is disallowed, the value is forced to 1.0 per pressed axis (`MovementHandler.java#L79-L81`).

### Curve and deadzone

- `PolarUtil.calculate` computes `inputR = x*x + y*y` (the squared magnitude, no square root), clamps it to [0, 1], applies the deadzone as `(r - dz) / (1 - dz)`, then rebuilds x and y from `atan2` and that `r`: https://github.com/TeamMidnightDust/MidnightControls/blob/719dfdfe9f137b55d7314c9ed87b94c95c170292/src/main/java/eu/midnightdust/midnightcontrols/client/util/MathUtil.java#L14-L21
- Because `r` is the squared length, a stick at half tilt gives 0.25 before the deadzone, so speed is quadratic in tilt, and the 0.15 deadzone is compared against that squared value (it opens at about 39% physical tilt). Whether the squaring is intended is unverified; the code carries no comment. It is the observed behavior of the file at this commit.
- Config defaults: `leftDeadZone = 0.15`, with a reset routine that sets `0.25`; per-axis "max analog value" sliders from 0.25 to 1 (default 1), where the axis value is divided by the max and capped at 1: https://github.com/TeamMidnightDust/MidnightControls/blob/719dfdfe9f137b55d7314c9ed87b94c95c170292/src/main/java/eu/midnightdust/midnightcontrols/client/MidnightControlsConfig.java#L93-L100 and `MidnightInput.java#L507-L514`.
- Left-stick values are sent through `fetchJoystickInput` (`MidnightInput.java`, from the line `polarUtil.calculate(buffer.get(GLFW_GAMEPAD_AXIS_LEFT_X) ...`).

### Sprint and sneak

- Sprint is the `SPRINT` button binding (left stick click) with a toggle handler: `ButtonBinding.java` and `InputHandlers.handleToggleSprint`. No tilt condition was found in this repository.
- `MovementHandler` sets `slowdownFactor = 1.f` with the comment "LocalPlayer#modifyInput already applies the slowdown for us now. (1.21.11)": `MovementHandler.java#L83-L84`. So vanilla scales the vector for sneaking after the mod writes it. The changelog of v1.12.0 says it "fixes sneak movement being too slow": https://modrinth.com/mod/midnightcontrols/changelog

### Server-side trouble

`isAnalogMovementAllowed()` is false when the server IP matches `anticheatServers`, default `.*(hypixel.net)`: `MidnightControlsConfig.java#L192` and `#L481-L488`. The v1.12.0 changelog gives the reason: "to avoid laggy movement and potential bans": https://modrinth.com/mod/midnightcontrols/changelog

## Control Flex (third mod, docs only)

Its CurseForge page describes "a continuous 360 degree move vector: any angle, and a light push walks slowly", an "Analog Smooth" mode ("the console-style feel") and a "Keyboard-like 8-way" mode that snaps to eight directions, with the keyboard-like mode as the default on public servers and Realms: https://www.curseforge.com/minecraft/mc-mods/control-flex . Source not read; mod docs only.

## Bedrock

- The wiki describes controller walking as "The player walks at an angle equal to the angle of the joystick relative to the direction the camera is facing": https://minecraft.wiki/w/Walking . The page does not say whether speed follows tilt.
- Sprint: the controller section of https://minecraft.wiki/w/Controls lists the left stick click as Sprint (LS on Xbox, L on Switch, L3 on PlayStation). The tutorial page says "You can sprint moving left thumb forward two times": https://minecraft.wiki/w/Tutorial:Playing_with_a_controller . Neither gives a tilt value. Easy sprint on touch is "holding the joystick forward" (https://minecraft.wiki/w/Settings), but that is the touch joystick, not a gamepad.
- Sneak: B / Circle in the controls table; on gamepad the right stick click toggles sneaking (https://minecraft.wiki/w/Sneaking). Nothing is documented about sneaking with a partial tilt.
- Wiki speeds, for scale: walking about 4.317 m/s, sprinting about 5.612 m/s (https://minecraft.wiki/w/Sprinting), sneaking about 1.3 m/s (https://minecraft.wiki/w/Sneaking).
- Controller settings in Bedrock: Camera Sensitivity, Controller Cursor Sensitivity, Auto jump, no movement deadzone entry (https://minecraft.wiki/w/Settings; first 100000 characters of the page were read).
- Unverified: whether Bedrock walks slower at partial tilt, its curve, its deadzone value, and its sprint tilt threshold. No Mojang document or Mojira ticket found states them. The Control Flex text calling analog "the console-style feel" is an indirect hint only. Closes with: measuring the Bedrock client on the PC (stick axis fed from a controller test tool, player speed read from coordinates per second), or a Mojang statement.
- Bug reports found while searching show the Bedrock clients take analog axis input (for example half-range readings on an uncalibrated Switch Pro controller): https://bugs.mojang.com/browse/MCPE/issues/MCPE-62113 . They do not answer the questions above.

## What this means for torch-client

Source for the current state: `src/gamepad.rs` reduces the left stick to four booleans in `stick_walk`.

- The accepted Java approach is: radial deadzone, rescale the remaining range to 0..1, keep the stick angle, clip length to 1, write a vector. Linear speed is the simplest option and is what Controlify ships.
- Sprint should stay a separate action; if a tilt gate is wanted, Controlify's rule is a forward component of at least 0.8.
- Keep a keyboard-like fallback (Controlify snaps at 0.5 per axis), because anti-cheats on servers have flagged analog input twice (Controlify #366, MidnightControls v1.12.0).
