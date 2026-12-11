# Sunbird plugins

Larger [Sunbird](https://github.com/sunbird-tools/sunbird) plugins, built here and shipped through the official catalog.

| Plugin | Description |
|---|---|
| [`fakenitro`](fakenitro) | Unlocks Nitro stream quality, themes and app icons, sends custom emojis and stickers as links, and renders fake emojis, stickers, and GIFs as real ones |
| [`gif-provider-switcher`](gif-provider-switcher) | Searches GIFs on Tenor, Giphy, or Klipy |
| [`keyword-notify`](keyword-notify) | Notifies you when someone says one of your keywords or regexes in the servers you pick |
| [`message-logger`](message-logger) | Keeps deleted messages and edit history |
| [`permissions-viewer`](permissions-viewer) | Shows someone's roles and permissions on a server and in a channel |
| [`platform-indicators`](platform-indicators) | Shows which devices people are online from: desktop, mobile, web or console |
| [`relationship-notifier`](relationship-notifier) | Notifies you when you lose a friend, a friend request, a server or a group |
| [`reviewdb`](reviewdb) | Adds a ReviewDB tab to user profiles |

## Building

Needs the toolchain in `rust-toolchain.toml`, binaryen's `wasm-opt`, and `plugin-pack` from the sunbird commit pinned in `Cargo.toml`:

```sh
cargo install --locked --git https://github.com/sunbird-tools/sunbird --rev <rev> plugin-pack
plugin-pack */ --out dist
```

`plugin-pack` builds every plugin into `dist/<name>.wasm`, the component Sunbird loads. Install one in Sunbird through Plugins, Install from file.

## Publishing

Each plugin has its own numeric x.y.z version in its SDK manifest. Bump it with every
plugin change. CI compares it with the signed registry and packs changed plugins
independently. Shared build inputs rebuild all plugins, but only higher versions publish.
A pull request never publishes. A successful main build appends immutable files on the
registry branch and replaces the signed index in the same commit. Concurrent publishers
retry against the latest signed snapshot. To undo a broken release, publish a fixed
build with a higher version.

The public index is at https://sunbird-plugin-registry.mantikafasi.workers.dev/index.json.
Each entry resolves to /<name>/<version>/plugin.wasm and manifest.json. The index signature
covers the UTF-8 payload string exactly. Clients pin the Ed25519 public key from
registry/public-key.hex and verify the SHA-256 of each download. Only the publish step
receives the Actions signing secret. A key change requires updating the site and runtime.

Run node --test registry/test.mjs for the publisher checks. Deploy registry/worker.mjs
with Wrangler as sunbird-plugin-registry. The intended route is plugins.sunbird.tools/*.
Changing a plugin needs no Worker deploy.

Bump the SDK by changing rev in Cargo.toml and running cargo update -p sunbird-sdk.
