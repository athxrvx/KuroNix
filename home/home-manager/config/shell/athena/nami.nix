{ pkgs, ... }:
let
  lib = pkgs.lib;
  nami = pkgs.stdenv.mkDerivation {
    pname = "nami";
    version = "0.1.0";
    src = ./nami-rs;

    nativeBuildInputs = [ pkgs.rustc pkgs.makeWrapper ];

    buildPhase = ''
      runHook preBuild
      rustc --edition=2021 -C opt-level=2 -C strip=symbols src/main.rs -o nami
      runHook postBuild
    '';

    installPhase = ''
      runHook preInstall
      install -Dm755 nami $out/bin/nami
      runHook postInstall
    '';

    postFixup = ''
      wrapProgram $out/bin/nami --prefix PATH : ${lib.makeBinPath [
        pkgs.nix
        pkgs.fzf
        pkgs.coreutils
        pkgs.git
      ]}
    '';

    meta = {
      description = "fzf-driven devShell launcher for the Kuro flake";
      mainProgram = "nami";
    };
  };
in
{
  home.packages = [ nami ];
}
