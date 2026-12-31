# Rebuilding the content filters

Rustotube ships a static snapshot, not a full browser extension. A normal Rust build reads `src/ubo/core.js`, `rules.txt`, `cosmetic.txt` and `generic.txt` at compile time. There is no Node.js dependency at runtime and no automatic subscription update.

## Network filtering

The matcher is [Raymond Hill's uBlock Origin](https://github.com/gorhill/uBlock) (`@gorhill/ubo-core` 0.1.30, pinned by `package-lock.json`). `network.txt` is a selected subset of [uAssets](https://github.com/uBlockOrigin/uAssets/tree/master/filters) with seven additional third-party rules. See the [GPL v3 license](../../licenses/ubo-GPL-3.0.txt). Keep the upstream notices and corresponding source available when redistributing. Review the licenses of all dependencies before shipping a combined binary.

From this directory, with Node.js and npm:

```sh
npm ci --ignore-scripts --no-audit --no-fund
node build.mjs
```

`matcher.js` adapts the network matcher and public suffix data to a private QuickJS context. `build.mjs` uses the upstream compiler and esbuild to produce the compiled rules and bundle. To update the list, review the upstream `filters.txt`, `privacy.txt` and `unbreak.txt` files first. Run `python extract.py filters.txt privacy.txt unbreak.txt`, inspect the changes to `network.txt`, rebuild, then run `cargo test --locked` at the repository root.

## Cosmetic filtering

`python cosmetic.py filters.txt privacy.txt unbreak.txt` selects static domain rules and exceptions for `src/ubo/cosmetic.txt`. This intentionally skips conditional sections, procedural operators and scriptlets. `generic.txt` contains separate Rustotube rules. The native CSS engine applies the resulting selectors before layout, without exposing the filter code to the document. Run `cargo test --locked hides_before_layout` to check that hidden content does not contribute layout or image requests.
