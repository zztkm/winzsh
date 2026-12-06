---
title: Building from source
post_slug: build
og_image: og/docs.png
description: Get the winzsh source code, build it with Rust and MSVC, and run it on Windows 11 x64.
---

# Building from source

Follow these steps to try changes to winzsh locally. You don't need a build environment just to use the shell. To download a release instead, see [Getting started](index.html).

## Prerequisites

On Windows 11 x64, install Git, [rustup](https://rustup.rs/), and the MSVC build tools. You can install MSVC and the Windows SDK through the **Desktop development with C++** workload in Visual Studio Build Tools.

## Build and run

Run the following commands in PowerShell. If you've already cloned the repository, start with `cargo build` from the repository root. rustup uses the Rust version pinned in `rust-toolchain.toml`.

```powershell
git clone https://github.com/zztkm/winzsh.git
cd winzsh
cargo build --locked --release
.\target\release\winzsh.exe
```

At the winzsh prompt, type `version` to check the version you built. Type `exit` to return to PowerShell.
