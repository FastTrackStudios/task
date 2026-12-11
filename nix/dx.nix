# dx (dioxus-cli) at the version of the dioxus crate in Cargo.lock
# (0.8.0-alpha.3): dx writes the asset!() table into the binary it builds,
# and only the matching version can. nixpkgs' recipe with its source moved
# to the crates.io release, as Drive builds it (drive/nix/dx.nix): the same
# hashes, so the same store path. The fleet's dx (devenv-fleet/dioxus) is
# 0.8.0-alpha.0; drop this override once the fleet moves to alpha.3.
{
  dioxus-cli,
  fetchCrate,
  rustPlatform,
}:
dioxus-cli.overrideAttrs (
  final: prev: {
    version = "0.8.0-alpha.3";
    src = fetchCrate {
      pname = "dioxus-cli";
      inherit (final) version;
      hash = "sha256-n1Lk9eCjr1vGqvCDbrOmbU7TTvdcGdx/chRsj4Z3a+Q=";
    };
    cargoDeps = rustPlatform.fetchCargoVendor {
      inherit (final) src;
      name = "dioxus-cli-${final.version}-vendor";
      hash = "sha256-nqGrW0Sf7DWdrSXSKcSl+FlO+1NY4uZA7G7G4AGItuw=";
    };
    # DX_NO_RUSTC_WRAPPER=1 (scripts/bundle/*.sh set it): base builds run plain
    # cargo, so the dev shell's RUSTC_WRAPPER (kache) caches every crate and
    # dx bundles share artifacts with `cargo build`. Without it dx puts its
    # own rustc wrapper in front and every bundle compiles from scratch.
    # Old Studio's patch (nix/modules/dx-no-rustc-wrapper.patch), as is.
    patches = [ ./dx-no-rustc-wrapper.patch ];
    # --wasm-split's call graph read call_indirect type indices as symbols, so
    # a split whose entry sat among the first symbols kept all its code in
    # the page's first download (docs/web.md, "The page in chunks"). The
    # splitter is a vendored crate: patched in the vendor copy.
    postPatch = (prev.postPatch or "") + ''
      patch -p1 -d "$cargoDepsCopy/source-registry-0/wasm-split-cli-0.8.0-alpha.3" < ${./wasm-split-type-relocs.patch}
    '';
    doCheck = false;
    doInstallCheck = false;
  }
)
