# Task's dev environment. devenv-fleet's `rust` module (devenv.yaml) gives the
# toolchain, mold, just and the kache wrapper; nothing here may set RUSTFLAGS,
# CARGO_TARGET_DIR or CARGO_HOME. CI enters this same shell:
# `devenv shell -- <cmd>`. Copied from Studio's rewrite, without its audio
# and window libraries; native libraries join here when a crate needs one.
{ pkgs, lib, inputs, ... }:
let
  pkgsDx = import inputs.nixpkgs-dx { inherit (pkgs.stdenv) system; };
  # The desktop app's window is a webview (wry/tao): webkit2gtk, soup3 and
  # gtk-sys are each a pkg-config lookup at build time. As old Task's shell
  # had them.
  webview = with pkgs; [
    glib
    gtk3
    gdk-pixbuf
    pango
    cairo
    atk
    harfbuzz
    libsoup_3
    webkitgtk_4_1
    xdotool
    libx11
    libxcursor
    libxrandr
    libxi
    libxcb
    libxkbcommon
    wayland
    libGL
  ];
in
{
  # The web app is built with `dx bundle --platform web`: dx must be the
  # version of the dioxus crate in Cargo.lock (nix/dx.nix).
  fleet.dioxus.package = pkgsDx.callPackage ./nix/dx.nix { };
  # wasm-bindgen-cli at the wasm-bindgen of Cargo.lock (0.2.130): the fleet's
  # default is 0.2.127, and dx refuses a CLI that is not the lockfile's.
  fleet.dioxus.wasmBindgen = {
    version = "0.2.130";
    hash = "sha256-9Og1O/6/VC3sc5hBjoIWBErmLW2UHGMsTQO+6+m/dng=";
    cargoHash = "sha256-j81sUf1m5yXU4FJfGj7GV+hdqVCV8mRmNb0QIsMCjqw=";
  };

  packages = with pkgs; [ pkg-config gh ] ++ lib.optionals stdenv.isLinux webview;

  env = {
    # openssl-sys finds OpenSSL here (a reqwest with native-tls).
    OPENSSL_LIB_DIR = "${lib.getLib pkgs.openssl}/lib";
    OPENSSL_INCLUDE_DIR = "${lib.getDev pkgs.openssl}/include";
    OPENSSL_NO_VENDOR = "1";
  }
  // lib.optionalAttrs pkgs.stdenv.isLinux {
    # Point the loader at what the linker found, so the desktop app and its
    # tests run from this shell.
    LD_LIBRARY_PATH = lib.makeLibraryPath (webview ++ [ pkgs.stdenv.cc.cc.lib ]);
    XDG_DATA_DIRS = "${pkgs.gsettings-desktop-schemas}/share/gsettings-schemas/${pkgs.gsettings-desktop-schemas.name}:${pkgs.gtk3}/share/gsettings-schemas/${pkgs.gtk3.name}";
    # WebKitGTK's accelerated compositing fails on NixOS (GBM buffer error,
    # white window): https://github.com/NixOS/nixpkgs/issues/32580
    WEBKIT_DISABLE_COMPOSITING_MODE = "1";
  };
}
