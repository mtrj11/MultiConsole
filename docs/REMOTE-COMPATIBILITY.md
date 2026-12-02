# Remote play between app versions

App versions do not need to match. Remote play depends on compatible streaming
and controller formats for the session. Only the host runs the game and emulator;
guests do not need a copy of either.

The v0.1.4 and v0.1.5 frontends use the same native streaming runtime as v0.1.3. These versions
can use the existing N64, GameCube and Wii paths. This does not add online support
for the newly listed consoles. An older app cannot gain a new console's remote
controls simply because the newer host can launch it.

If the host uses an unsupported input format or requires a missing feature, the
connection reports what needs updating. Pairing, certificate verification,
player ownership and input validation still apply. Local runtime checksum checks
remain strict: compatibility between PCs does not permit mixing runtime files
within an installation.

## Compatibility policy

| Interface | Supported contract | What must stay compatible |
| --- | --- | --- |
| N64 / GameCube guest keyboard | 24-key layout, v1 | Key order and explicit acceptance |
| Wii waiting lobby | v1 | Four slots, claims, revision, session and ticket ownership |
| Wii input | v2 | Buttons, motion, IR, Nunchuk motion and live attachment state |
| Video / audio / gamepads | Bundled GameStream runtime | Existing Moonlight/Sunshine negotiation |

New readers ignore optional response metadata, such as an app version or display
name. Required fields retain their types and validation. A future host may use
`required_features` to declare mandatory extensions; unknown requirements fail
closed. The recognized baseline names are `keyboard-24-v1`, `wii-lobby-v1`, and
`wii-input-v2`, each valid only on its corresponding interface. Keyboard replies
without a `v` field retain the original v1 meaning. An explicit unknown version
never falls back to v1.

Requests and native server responses are unchanged through v0.1.5, so existing clients
continue to receive the format they understand. Older clients may reject extra
metadata: do not add fields to their responses without negotiation. A breaking
input or ownership change needs a new protocol, not just a new app release number.

The v0.1.5 launcher embeds its revised Wii acquisition helper separately from the
pinned streaming package. Its existing JSON input/output and Wii v2 network
contract are unchanged. Local hash verification and Defender scanning still apply.

Automated tests cover baseline and additive responses, unchanged claim requests,
Player 2 routing, unknown protocol/features, and malformed or duplicate slots.
These tests are not a substitute for physical controller and two-PC gameplay tests.
