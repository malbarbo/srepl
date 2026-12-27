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
        targets = [
          "wasm32-wasip1"
          "x86_64-unknown-linux-musl"
          "aarch64-unknown-linux-musl"
        ];
      };
      # The path of the C compiler that builds for musl on another system.
      # It is not in the PATH, where its variables would reach the compiler of
      # this machine.
      musl = cross: "${cross.stdenv.cc}/bin/${cross.stdenv.cc.targetPrefix}cc";
      muslX86 = musl pkgs.pkgsCross.musl64;
      muslArm = musl pkgs.pkgsCross.aarch64-multiplatform-musl;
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
        # `make test-musl` uses these. Without the CC of a target, a build for it
        # takes the CC of the shell, which is for glibc.
        CC_x86_64_unknown_linux_musl = muslX86;
        CC_aarch64_unknown_linux_musl = muslArm;
        CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER = muslX86;
        CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER = muslArm;
        CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUNNER = "${pkgs.qemu-user}/bin/qemu-aarch64";
        # A value from outside names a local copy, to change both at once.
        shellHook = ''
          export WAMR_DIR="''${WAMR_DIR:-${wamr}}"
        '';
      };
    };
}
