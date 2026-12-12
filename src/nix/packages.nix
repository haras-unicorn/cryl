{ inputs, self, ... }:

{
  perSystem =
    { lib, pkgs, ... }:
    let
      tools = {
        inherit (pkgs)
          age
          sops
          nebula
          openssl
          mkpasswd
          openssh
          wireguard-tools
          vault
          vault-medusa
          libargon2
          ssss
          cockroachdb
          bubblewrap
          nushell
          ceph
          ;
      };

      toolPackages = builtins.attrValues tools;

      cratePath = "src/crates/cryl";

      cargoToml = builtins.fromTOML (builtins.readFile "${self}/${cratePath}/Cargo.toml");

      staticTarget = "${pkgs.stdenv.hostPlatform.parsed.cpu.name}-unknown-linux-musl";

      rust = pkgs.harasPackages.rust.mkRustToolchain {
        rustOverlay = inputs.haraspkgs.inputs.rust-overlay;
        targets = [ staticTarget ];
        components = [
          "rustfmt"
          "clippy"
          "rust-analyzer"
          "rust-src"
        ];
      };

      craneLib = pkgs.harasPackages.rust.mkCraneLib {
        crane = inputs.haraspkgs.inputs.crane;
        toolchain = rust;
      };

      versionPatches = lib.concatStringsSep "\n" (
        lib.mapAttrsToList (name: tool: ''
          sed -i 's|versions.insert("${name}", "dev")|versions.insert("${name}", "${
            tool.version or "unknown"
          }")|' ${cratePath}/src/versions.rs
        '') tools
      );

      compiled = pkgs.harasPackages.rust.mkRustPackage {
        inherit craneLib;
        src = self;
        pname = cargoToml.package.name;
        version = cargoToml.package.version;
        crate = cargoToml.package.name;
        env = {
          CARGO_BUILD_TARGET = staticTarget;
          CARGO_BUILD_RUSTFLAGS = "-C target-feature=+crt-static";
        };
        meta.description = cargoToml.package.description;
      };

      unwrapped = compiled.unwrapped.overrideAttrs {
        # NOTE: the tests need containers and every external tool at run time
        doCheck = false;
        postPatch = versionPatches;
      };

      toolbox = pkgs.symlinkJoin {
        name = "cryl-tools";
        paths = toolPackages;
      };

      wrapped = pkgs.symlinkJoin {
        name = "cryl-wrapped";
        paths = [ unwrapped ];
        nativeBuildInputs = [ pkgs.makeWrapper ];
        postBuild = ''
          wrapProgram $out/bin/cryl \
            --prefix PATH : ${lib.makeBinPath toolPackages}
        '';
        meta = {
          description = cargoToml.package.description;
          mainProgram = "cryl";
        };
      };

      # TODO: find a way to bundle the whole thing
      bundled = pkgs.runCommand "cryl-bundled" { buildInputs = [ pkgs.makeself ]; } ''
        mkdir -p bundle_dir/bin

        cp ${unwrapped}/bin/cryl bundle_dir/bin/
        cp ${toolbox}/bin/* bundle_dir/bin/

        makeself bundle_dir cryl.run "Secret generation tool" \
          'export PATH=$PATH:$1/bin; exec ./bin/cryl'

        mv cryl.run $out
      '';
    in
    {
      packages = {
        inherit rust unwrapped;
        tools = toolbox;
        default = wrapped;
        cryl = wrapped;
        standalone = bundled;
      };
    };
}
