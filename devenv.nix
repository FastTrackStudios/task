# Task's dev environment. devenv-fleet's `rust` module (devenv.yaml) gives the
# toolchain, mold, just and the kache wrapper; nothing here may set RUSTFLAGS,
# CARGO_TARGET_DIR or CARGO_HOME. CI enters this same shell:
# `devenv shell -- <cmd>`. Copied from Studio's rewrite, without its audio
# and window libraries; native libraries join here when a crate needs one.
{ pkgs, lib, inputs, ... }:
let
  pkgsDx = import inputs.nixpkgs-dx { inherit (pkgs.stdenv) system; };
in
{
  # The web app is built with `dx bundle --platform web`: dx must be the
  # version of the dioxus crate in Cargo.lock (nix/dx.nix).
  fleet.dioxus.package = pkgsDx.callPackage ./nix/dx.nix { };

  packages = with pkgs; [ pkg-config ];

  env = {
    # openssl-sys finds OpenSSL here (a reqwest with native-tls).
    OPENSSL_LIB_DIR = "${lib.getLib pkgs.openssl}/lib";
    OPENSSL_INCLUDE_DIR = "${lib.getDev pkgs.openssl}/include";
    OPENSSL_NO_VENDOR = "1";
  };
}
