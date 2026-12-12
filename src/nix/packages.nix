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

        goArch = final.stdenv.hostPlatform.go.GOARCH;

        vaultImageHashes = {
          amd64 = "sha256-LjRbqQykPXWgpjZqq09bAjcqLKxSmz+Y0uGYP8TmUII=";
        };

        vaultImage = final.harasPackages.makePodmanImage {
          imageName = "hashicorp/vault";
          imageDigest = "sha256:14be0a8eb323181a56d10facab3b424809d9921e85d2f2678126ce232766a8e1";
          hash =
            vaultImageHashes.${goArch}
              or (builtins.throw "hashicorp/vault has no ${goArch} hash, get it with nix-prefetch-docker");
          os = "linux";
          arch = goArch;
          finalImageName = "docker.io/hashicorp/vault";
          finalImageTag = "1.14";
        };

        versionPatches = lib.concatStringsSep "\n" (
          lib.mapAttrsToList (name: tool: ''
            sed -i 's|versions.insert("${name}", "dev")|versions.insert("${name}", "${tool.version or "unknown"}")|' ${cratePath}/src/versions.rs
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
        cryl-image-vault = vaultImage;
        cryl-unwrapped = unwrapped;
        cryl-standalone = bundled;
        cryl = wrapped;

        # NOTE: haraspkgs derives packages and apps from the overlay names, so
        # this is how a flake gets a default package and a default app
        default = wrapped;
      };
  };
}
