# Controller guide assets and attribution

The N64, GameCube and Wii Remote guides render the online models supplied by the user on 2026-11-25.
They replace the rejected procedural illustrations. Original mesh proportions
are retained. The separate Nunchuk study below is an original approximation.

## Models — all CC BY 4.0

- **Lowpoly N64 Controller**, **morejpeg** (@morejpeg)
  https://sketchfab.com/3d-models/lowpoly-n64-controller-5f987066e313499d941241f958883650
  User chose this low-poly model for its proportions. Original OBJ/MTL from
  `lowpoly-n64-controller.zip`; repaired face/custom-normal artifacts, retained
  the original faceted geometry and materials. Renders use new cameras/lights.
  Archive SHA-256: `1e4eac91175107586ed40755f83ce27baa6a5af35aaee664b68a3b3fb6a70c8e`.

- **Nintendo GameCube Controller**, **Josevan Danusastra** (@JosevanD2)
  https://sketchfab.com/3d-models/nintendo-gamecube-controller-01d506e601b64668b82195e914af54f1
  Original OBJ and supplied texture maps from `nintendo-gamecube-controller.zip`.
  The archive omitted its MTL; button material links were reconstructed from the
  supplied texture names. Plain indigo shell materials remove manufacturer logos;
  button textures and original geometry remain. New cameras/lights.
  Archive SHA-256: `01c5bf3c06403462da298934c1c82c30d0c3793ea51eb3ad33cd0a7ec413f866`.

- **Wiimote**, **CrispyFace**
  https://sketchfab.com/3d-models/wiimote-c582508978714059ae03db55ee3ad54c
  Original Blender mesh and textures from `wiimote.zip`. Removed Wii logo object;
  relinked supplied textures, substituted Blender's built-in font for the missing
  external font, and omitted an unavailable power-icon texture plane. Adjusted
  material subsurface/transmission settings for the guide; new cameras/lights.
  Archive SHA-256: `8aa7e476dbbc6b15426efe728fc670ea7dd8fa3faa9cde1ac4606df4f4949de5`.

License for these models and their rendered derivatives:
https://creativecommons.org/licenses/by/4.0/
Keep the creator names, source links, license link and modification notices with
redistributed guides. No creator or manufacturer endorsement is implied. These
are authored visual models, not dimension-certified CAD reproductions.

## Build and verification

- All three original archives and their extracted/nested contents passed Windows
  Defender custom scans before import (no threats found). Blender ran with
  `--disable-autoexec`; downloaded scripts were not executed.
- Original inputs and normalized inspection data are retained under
  `local/downloaded-controller-models`. `inspect-controller-imports.py` imports
  those staged files. `render-downloaded-controller-guides.py` makes the sanitized,
  packed `.blend` files, transparent PNGs and new projected `anchors.json`.
- `build-controller-guides.py` now calls that renderer. The former procedural
  builder is retained only as `local/rejected-procedural-guide-builder.py`.
- App credits appear under each guide. N64/GameCube mapping uses front/rear
  highlights. Wii has a separate button-reference selector; it is not a new
  Wii mapping/capture implementation.

## Original Nunchuk study — November 30, 2026

Built from scratch in Blender using the user's supplied still image and rotating
reference video. No third-party mesh, texture or embedded code was imported.
The source model's license was not supplied; no license for that source is claimed.
This is an unbranded visual study, not a dimension-certified OEM reproduction.
Editable source: nunchuk.blend; reproducible builder: scripts/build-nunchuk-guide.py.
The model includes a curved grip, separate C/Z controls, octagonal stick gate,
concave rubber cap, shell seam and cable strain relief. Front/rear camera
projections drive the optional mapping highlights. All resources are local.
The user video was copied to local/nunchuk-reference and passed Defender before decoding.
It is reference-only and is not included in the portable distribution.
