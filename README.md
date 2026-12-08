# CallSlot by IU3NNX

CallSlot is an open-source digital voice terminal for amateur radio, built with Rust and WebAssembly. Open it on a computer or phone, configure your station profile, select a destination and use the on-screen PTT to talk through a network bridge.

**[Open CallSlot](https://iu3nnx.com/)** · **[Report an issue](https://github.com/nicolacalvio/callslot/issues)**

Created by Nicola Calvio, **IU3NNX**, to share experiments in amateur radio, digital voice and browser technology.

## What it does

- DMR through Homebrew and BrandMeister Open DMR Terminal.
- Client-side AMBE+2 encoding and decoding with a separate mbelib-neo WebAssembly module, with native bridge fallback.
- Guided station profiles, master and destination selection, talkgroup favourites and scanning.
- Callsign lookup, country flags and an activity log.
- A QSO logbook that starts at the first PTT after pressing Start QSO, records UTC time and radio mode, collects received callsigns and provides copy/share actions when the QSO ends.
- Local browser storage for profiles, favourites and saved QSOs.
- Responsive interface, Car Mode and 34 interface languages.

The repository also contains implementations for Yaesu System Fusion DN/VW through YSF/FCS, D-STAR REF/XRF/DCS, M17, P25, NXDN, EchoLink and AllStar/IAX2. Availability depends on the bridge configuration and destination. EchoLink requires the operator's proxy/directory configuration, and AllStar/IAX2 requires a configured gateway.

DMR and selected Fusion/D-STAR echo destinations have been exercised during development. Protocol support continues to evolve, and community interoperability reports are welcome.

For BrandMeister, use your own DMR ID and hotspot credentials. Access to each network follows that network's requirements.

## Architecture

The frontend is a Yew application compiled from Rust to WebAssembly. A separate Rust bridge in `air/` connects the browser's WebSocket session to the selected radio network over UDP.

For DMR, compatible clients load the mbelib-neo module and propose `dmr-ambe-v1` when opening a session. After the bridge confirms the format, the browser sends 9-byte AMBE+2 frames and receives 27-byte bursts. Other sessions use the existing PCM transport and native codecs.

Profiles and saved QSOs live in the browser's local storage. Connection credentials are sent to the bridge for network authentication. Operators can enable a server-side CSV usage log containing connection timestamps and callsigns. Browser storage and server logs have separate lifetimes.

## Build the frontend

Install Rust with the `wasm32-unknown-unknown` target and Trunk.

```sh
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
trunk build --release --public-url /
```

Trunk writes the frontend into `dist/`. Use the deployment subdirectory as `--public-url` when hosting under a path.

## Obtain the codec dependencies

The `third_party/` directory is excluded from Git. The source archive distributed with the hosted vocoder contains the corresponding mbelib-neo and PFFFT sources and their licenses.

Run these commands from the repository root.

```sh
curl --fail --location https://iu3nnx.com/dmr-vocoder-source.tar.gz --output codec-source.tar.gz
tar -xzf codec-source.tar.gz third_party
```

Upstream projects are [mbelib-neo](https://github.com/arancormonk/mbelib-neo) and [PFFFT](https://github.com/arancormonk/pffft). The deployed codec uses mbelib-neo 2.6.8 and PFFFT revision `80b9c0139c91b684579115f482f90db97abffdb2`.

## Build the browser vocoder

With Emscripten, CMake and the dependencies above available, run this after the Trunk build.

```sh
sh scripts/build-vocoder-wasm.sh dist
```

Deploy `dmr-vocoder.js`, `dmr-vocoder.wasm` and `dmr-vocoder-source.tar.gz` alongside the generated HTML. Serve JavaScript with a JavaScript MIME type and WASM with `application/wasm`. Rebuilding with Trunk clears its output directory, so build or copy the codec artifacts afterwards.

## Run the bridge

Docker builds the native codec and Rust bridge from the same dependencies.

```sh
docker build -t callslot-air .
docker run --rm -p 127.0.0.1:8770:8770 callslot-air
```

For local frontend development, `trunk serve` connects to `ws://127.0.0.1:8770`. Public deployments need HTTPS and a reverse proxy providing the bridge over WSS. The included JavaScript uses a same-directory `air` endpoint for self-hosted domains and the configured public bridge for the hosted service.

The supplied `docker-compose.yml` reflects the hosted deployment's external Docker network. Adapt that network and the volume paths to your environment, or use the standalone command above.

## Development and contributions

Bug reports, interoperability tests, translations and pull requests are welcome. For audio or connection problems, include the browser/device, protocol, destination and steps to reproduce. Keep station passwords out of reports.

With the native mbelib-neo static library built, run the bridge checks with

```sh
cargo test --manifest-path air/Cargo.toml --locked
```

To build that library on Linux with CMake and a C compiler installed, use

```sh
cmake -S third_party/mbelib-neo -B third_party/mbelib-neo/build \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
  -DFETCHCONTENT_SOURCE_DIR_MBELIB_PFFFT="$PWD/third_party/pffft"
cmake --build third_party/mbelib-neo/build --target mbe-static --parallel 2
```

The native bridge also uses system Codec2 and GSM libraries for the relevant modes.

## License and credits

The frontend Rust crate and root-level project material use the [MIT license](LICENSE), except for files carrying their own license notice. The native bridge and codec glue in `air/`, and the codec build script, use [GPL-2.0-or-later](air/LICENSE). The mbelib-neo WebAssembly codec and its source distribution preserve the upstream licenses and notices, including the ISC DMR interleaving tables and PFFFT notices.

CallSlot builds on work by the mbelib-neo, PFFFT, Codec2 and GSM codec projects. [DroidStar](https://github.com/nostar/DroidStar) was a reference during protocol development. See individual source files and dependency licenses for attribution.
