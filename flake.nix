{
  description = "srepl: the tools of the build, the checks and the tests";

  # The stable release, locked by flake.lock, so an update brings only fixes.
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";

  # The Rust of nixpkgs has no standard library for wasm32-wasip1, which
  # `make check` builds for.
  inputs.rust-overlay = {
    url = "github:oxalica/rust-overlay";
    inputs.nixpkgs.follows = "nixpkgs";
  };

  # The host that runs an engine in the browser. `make test-web` runs the
  # tests on it. The repository is private, so the fetch needs a key.
  inputs.simplecode = {
    url = "git+ssh://git@github.com/malbarbo/simplecode";
    flake = false;
  };

  # The interpreter of the feature `wamr`: a fork of WAMR with the changes that
  # srepl needs, in a private repository.
  inputs.wamr = {
    url = "git+ssh://git@github.com/malbarbo/wamr-work";
    flake = false;
  };

  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
      simplecode,
      wamr,
    }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs {
        inherit system;
        overlays = [ rust-overlay.overlays.default ];
      };
      rust = pkgs.rust-bin.stable."1.100.1".default.override {
        # llvm-tools gives the llvm-cov and llvm-profdata of the LLVM that
        # this rustc uses, which scripts/coverage.sh needs.
        extensions = [
          "clippy"
          "llvm-tools"
          "rustfmt"
        ];
        targets = [ "wasm32-wasip1" ];
      };
    in
    {
      # mkShell, not mkShellNoCC: wasmtime builds C with cc.
      devShells.${system}.default = pkgs.mkShell {
        packages = [
          rust
        ]
        ++ (with pkgs; [
          # build.rs builds WAMR with it.
          cmake
          deno
          git
          nixfmt
          # scripts/coverage.sh reads the JSON of cargo and llvm-cov.
          python3
        ]);
        SIMPLECODE = "${simplecode}";
        # A value from outside names a local copy, to change both at once.
        shellHook = ''
          export WAMR_DIR="''${WAMR_DIR:-${wamr}}"
        '';
      };
    };
}
