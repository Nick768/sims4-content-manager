{
  description = "Sims 4 Content Manager – Build-Umgebung (Rust, Windows-Cross-Build, Wine)";

  inputs.nixpkgs.url = "nixpkgs";

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs { inherit system; };
      mingw = pkgs.pkgsCross.mingwW64.stdenv.cc;
    in {
      devShells.${system}.default = pkgs.mkShell {
        packages = [
          mingw
          pkgs.wine64
          pkgs.python3
          pkgs.jq
        ];
        shellHook = ''
          export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=${mingw}/bin/x86_64-w64-mingw32-gcc
          export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_AR=${pkgs.pkgsCross.mingwW64.stdenv.cc.bintools}/bin/x86_64-w64-mingw32-ar
          echo "Sims4 Content Manager dev shell – Windows-Linker: $CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER"
        '';
      };
    };
}
