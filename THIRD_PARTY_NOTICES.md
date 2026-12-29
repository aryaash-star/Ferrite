# Third-Party Notices

This repository includes or adapts the following third-party code and assets. Unless noted otherwise, MIT-licensed items share the license text at the bottom of this file.

## Vendored Dependencies (`third_party/`)

- **wgpu-hal 30.0.1** (`third_party/wgpu-hal`) — gfx-rs developers. MIT / Apache-2.0 (`LICENSE.MIT`, `LICENSE.APACHE`). Includes upstream Vulkan/Metal/VSync-off and GL texture-limit fixes.
- **naga 30.0.1** (`third_party/naga`) — gfx-rs developers. MIT / Apache-2.0 (`LICENSE.MIT`, `LICENSE.APACHE`). Includes GLSL frontend fixes for shader packs.
- **libmimalloc-sys 0.1.49 & mimalloc v3** (`third_party/libmimalloc-sys`) — Octavian Oncescu; Copyright (c) 2018-2025 Microsoft Corporation, Daan Leijen. MIT (`LICENSE.txt`, `c_src/mimalloc/v3/LICENSE`). Uses portable `mi_popcount` on MSVC x86/x64.

## Adapted Code & Shaders

- **AMD FidelityFX SDK 1.1.4** (`crates/ferrite-client-render/src/gfx/frame_gen/{optical_flow,interpolation}.{rs,wgsl}`) — Copyright (C) 2024 Advanced Micro Devices, Inc. MIT. AMD and FidelityFX are trademarks of AMD; Ferrite is not affiliated with AMD.
- **BlueMap** (`crates/ferrite-client-render/src/bluemap.rs`) — Copyright (c) Blue (Lukas Rieger) and contributors. MIT.
- **Catnip / Ponder 1.0.82** (`crates/ferrite-client-render/src/fluid_render.rs`) — Copyright (c) 2022 The Create Team. MIT.
- **CIT Resewn** (`crates/ferrite-optifine/src/cit.rs`, `crates/ferrite-client-render/src/cit.rs`) — Copyright (c) 2021 SHsuperCM. MIT.
- **fdlibm 5.3** (`crates/ferrite-core/src/jmath/fdlibm.rs`, `crates/ferrite-core/src/geometry/trig.rs`) — Sun Microsystems, Inc. (notice below).
- **Flywheel 1.0.6** (`crates/ferrite-client-render/src/terrain.wgsl`) — Copyright (c) 2021-2024 Jozufozu. MIT.
- **FusionExamples** (`crates/ferrite-optifine/src/fusion/layout.rs`) — Copyright (c) 2024 Martijn van den Brand. MIT.
- **JOML 1.10.9** (`crates/ferrite-client-render/src/camera.rs`, `crates/ferrite-client-render/src/gfx/pack_uniforms.rs`) — Copyright (c) 2015-2026 Richard Greenlees. MIT.
- **PCG3D** (`crates/ferrite-client-render/src/hdr.wgsl`) — Copyright 2020 Mark Jarzynski & Marc Olano. MIT.
- **Starling** (`crates/ferrite-client-render/src/{touch,keypad,android_gamepad,android_runtime}*`) — Copyright (c) 2026 Ludovic Marie and the Horizon contributors. MIT.

## Fonts, Icons & Sprites

- **Pixelify Sans** (`crates/ferrite-theme/fonts/PixelifySans-*.ttf`) — The Pixelify Sans Project Authors. SIL OFL 1.1 (`OFL-PixelifySans.txt`).
- **Pixelarticons** (`crates/ferrite-theme/icons/pixel/*.svg`) — Gerrit Halfmann. MIT (`LICENSE-pixelarticons.txt`).
- **Hugeicons 4.4.0** (`crates/ferrite-theme/icons/glass/*.svg`) — Hugeicons. MIT (`LICENSE-hugeicons.txt`).
- **Simple Icons 13.21.0** (`crates/ferrite-theme/icons/glass/discord.svg`) — CC0 1.0. Discord's logo is a trademark of Discord Inc.
- **Just Enough Items 31.17.0.108** (`crates/ferrite-client-render/src/jei_recipes/`) — mezz and contributors. MIT (`LICENSE.txt`).
- **AppleSkin** (`appleskin/icons.png`, `appleskin/tooltip_hunger_outline.png`) — squeek502. Public domain (The Unlicense).

## Packaging & Excluded `launcher/` Assets

- **DirectX Shader Compiler v1.9.2609** (`tools/ci/fetch_dxc.py`, `packaging/windows/DXC-*`, `crates/ferrite-client-render/src/gfx/dx12_compiler.rs`) — Copyright (c) Microsoft Corporation. Not committed to this repo; when packaged for Windows x64, `dxcompiler.dll` is distributed under the Microsoft Software License Terms (`DXC-LICENSE-MS.txt`) and University of Illinois/NCSA License (`DXC-LICENSE-LLVM.txt`), not Ferrite's MIT license.
- **Mod Loader Logos** (`launcher/assets/logos/{fabric,quilt,neoforge,forge}.png`, excluded `launcher/` dir) — Fabric, Quilt (CC0 1.0), NeoForged (art by Ridanisaurus, CC BY 4.0), and Minecraft Forge. Each mark belongs to its respective project.
- **Microsoft Symbol** (`launcher/src/microsoft.rs`, excluded `launcher/` dir) — Reproduces Microsoft's `ms-symbollockup_mssymbol_19.svg`. Microsoft and its logo are trademarks of Microsoft; Ferrite is not endorsed by Microsoft.

---

## License Texts

### fdlibm Notice

> Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
>
> Developed at SunSoft, a Sun Microsystems, Inc. business. Permission to use, copy, modify, and distribute this software is freely granted, provided that this notice is preserved.

### MIT License (applies to MIT-licensed items above)

> Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.