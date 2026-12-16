{ inputs, self, ... }:

{
  self.overlays.overlays.cryl = {
    flake = true;

    value =
      final: _prev:
      let
        lib = final.lib;

        tools = {
          inherit (final)
            age
            sops
            openssl
            mkpasswd
            openssh
            wireguard-tools
            openbao
            vault-medusa
            libargon2
            ssss
            bubblewrap
            nushell
            ceph
            bash
            mount
            util-linux
            ;
        };

        toolPackages = builtins.attrValues tools;

        cratePath = "src/crates/cryl";

        cargoToml = builtins.fromTOML (
          builtins.readFile "${self}/${cratePath}/Cargo.toml"
        );

        staticTarget = "${final.stdenv.hostPlatform.parsed.cpu.name}-unknown-linux-musl";

        rust = final.harasPackages.rust.mkRustToolchain {
          rustOverlay = inputs.haraspkgs.inputs.rust-overlay;
          targets = [ staticTarget ];
          components = [
            "rustfmt"
            "clippy"
            "rust-analyzer"
            "rust-src"
          ];
        };

        craneLib = final.harasPackages.rust.mkCraneLib {
          crane = inputs.haraspkgs.inputs.crane;
          toolchain = rust;
        };

        vendor = craneLib.vendorCargoDeps {
          src = craneLib.cleanCargoSource self;
        };

        versionPatches = lib.concatStringsSep "\n" (
          lib.mapAttrsToList (name: tool: ''
            sed -i 's|package("${name}", "dev"|package("${name}", "${tool.version or "unknown"}"|' ${cratePath}/src/tools.rs
          '') tools
        );

        compiled = final.harasPackages.rust.mkRustPackage {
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

        toolbox = final.symlinkJoin {
          name = "cryl-tools";
          paths = toolPackages;
        };

        wrapped = final.symlinkJoin {
          name = "cryl-wrapped";
          paths = [ unwrapped ];
          nativeBuildInputs = [ final.makeWrapper ];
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
        bundled =
          final.runCommand "cryl-bundled" { buildInputs = [ final.makeself ]; }
            ''
              mkdir -p bundle_dir/bin

              cp ${unwrapped}/bin/cryl bundle_dir/bin/
              cp ${toolbox}/bin/* bundle_dir/bin/

              makeself bundle_dir cryl.run "Secret generation tool" \
                'export PATH=$PATH:$1/bin; exec ./bin/cryl'

              mv cryl.run $out
            '';
      in
      {
        # NOTE: the names are prefixed because overlay attributes are composed
        # un-namespaced and could shadow nixpkgs attributes
        cryl-toolchain = rust;
        cryl-tools = toolbox;
        cryl-vendor = vendor;
        cryl-unwrapped = unwrapped;
        cryl-standalone = bundled;
        cryl = wrapped;

        # NOTE: haraspkgs derives packages and apps from the overlay names, so
        # this is how a flake gets a default package and a default app
        default = wrapped;
      };
  };
}
