{
  self.devShells.default = {
    flake = true;

    value =
      {
        config,
        lib,
        pkgs,
        self,
        ...
      }:
      let
        system = pkgs.stdenv.hostPlatform.system;

        rust = self.packages.${system}.cryl-toolchain;

        tools = self.packages.${system}.cryl-tools;

        vendor = self.packages.${system}.cryl-vendor;

        staticTarget = "${pkgs.stdenv.hostPlatform.parsed.cpu.name}-unknown-linux-musl";

        # NOTE: only the Nix build sandbox needs this, and it is the only place
        # where the home is not writable. The shell already has the generated
        # link in `.cargo`, and there cargo keeps using the cache in the home. A
        # clean copy of the repository has no generated link.
        cargoSetup = ''
          if [ ! -w "$HOME" ]; then
            export CARGO_HOME="$PWD/target/cargo-home"
            mkdir -p "$CARGO_HOME" .cargo
            ln -sf ${vendor}/config.toml .cargo/config.toml
          fi
        '';

        yaml = pkgs.formats.yaml { };

        toml = pkgs.formats.toml { };

        json = pkgs.formats.json { };

        prettierConfig = yaml.generate "prettier.yaml" {
          printWidth = 80;
          tabWidth = 2;
          useTabs = false;
          trailingComma = "all";
          endOfLine = "lf";
          proseWrap = "always";
        };

        cspellConfig = yaml.generate "cspell.yaml" {
          useGitignore = true;
          version = "0.2";
          language = "en";
          ignorePaths = [
            "assets/schema.json"
            "flake.nix"
            "CHANGELOG.md"
          ];
          words = [
            "acreateserial"
            "attrset"
            "authtool"
            "bao"
            "bubblewrap"
            "bwrap"
            "cachix"
            "chdir"
            "clearenv"
            "clippy"
            "cryl"
            "diffie"
            "direnv"
            "docstring"
            "docstrings"
            "dotenv"
            "emojis"
            "envrc"
            "envsubst"
            "extfile"
            "genkey"
            "genpkey"
            "haras"
            "haraspkgs"
            "hostnames"
            "itertools"
            "jiff"
            "keygen"
            "keyid"
            "keypair"
            "langservers"
            "libargon"
            "libcrypto"
            "makeself"
            "markdownignore"
            "mdbook"
            "mkpasswd"
            "nixfmt"
            "nixos"
            "nixpkgs"
            "noout"
            "nosandbox"
            "nushell"
            "openbao"
            "paramgen"
            "pathlen"
            "pkey"
            "pkeyopt"
            "pkgs"
            "plz"
            "pname"
            "println"
            "pubout"
            "reqwest"
            "rsplit"
            "rustc"
            "sandboxed"
            "sandboxing"
            "schemars"
            "serde"
            "shamir"
            "shellcheck"
            "sshpass"
            "stdenv"
            "subdirs"
            "subkey"
            "subkeys"
            "subpath"
            "subpaths"
            "taplo"
            "testcontainers"
            "thiserror"
            "tmpfs"
            "vhost"
            "virtualisation"
            "vsock"
            "yescrypt"
            "nixpak"
            "pgid"
            "fieldless"
            "dtolnay"
            "ieni"
            "rustflags"
            "diffutils"
            "musl"
            "ldd"
            "hashicorp"
            "goarch"
            "setcap"
            "cnsa"
            "preshared"
            "pkeyopts"
            "secp"
            "nistp"
            "mountinfo"
            "ramfs"
            "noswap"
            "btrfs"
            "relatime"
            "subvol"
            "nosuid"
            "nodev"
            "cryls"
            "foldl"
          ];
        };

        markdownlintConfig = json.generate "markdownlint.json" {
          "$schema" =
            "https://raw.githubusercontent.com/DavidAnson/markdownlint/main/schema/markdownlint-config-schema.json";
          first-line-heading = false;
          fenced-code-language = false;
          line-length.tables = false;
          no-duplicate-heading = false;
        };

        markdownLinkCheckConfig = json.generate "markdown-link-check.json" {
          ignorePatterns = [
            { pattern = "^#"; }
            { pattern = "^https://localhost"; }
            { pattern = "^http://localhost"; }
            { pattern = "^https://haras-unicorn.github.io/cryl"; }
            { pattern = "^https://github.com/haras-unicorn/cryl"; }
          ];
        };

        helixServers = lib.mapAttrs (
          _: server:
          {
            inherit (server) command;
          }
          // lib.optionalAttrs (server.arguments != [ ]) {
            args = server.arguments;
          }
          // lib.optionalAttrs (server.config != { }) {
            inherit (server) config;
          }
        ) config.languages.servers;

        helixLanguages = lib.mapAttrsToList (
          name: language:
          {
            inherit name;
            auto-format = language.auto-format;
          }
          // lib.optionalAttrs (language.servers != [ ]) {
            language-servers = language.servers;
          }
          // lib.optionalAttrs (language.formatter != null) {
            formatter = {
              inherit (language.formatter) command;
            }
            // lib.optionalAttrs (language.formatter.arguments != [ ]) {
              args = language.formatter.arguments;
            };
          }
        ) config.languages.languages;

        helixLanguagesToml = toml.generate "languages.toml" (
          lib.optionalAttrs (helixServers != { }) {
            language-server = helixServers;
          }
          // lib.optionalAttrs (helixLanguages != [ ]) {
            language = helixLanguages;
          }
        );

        nixfmtWrapped = pkgs.harasPackages.makeBubblewrapWrapper {
          name = "nixfmt";
          package = pkgs.nixfmt;
        };

        prettierWrapped = pkgs.harasPackages.makeBubblewrapWrapper {
          name = "prettier";
          package = pkgs.prettier;
        };

        taploWrapped = pkgs.harasPackages.makeBubblewrapWrapper {
          name = "taplo";
          package = pkgs.taplo;
        };

        rustfmtConfig = toml.generate "rustfmt.toml" {
          max_width = 80;
          tab_spaces = 2;
        };

        # NOTE: `cargo fmt` and rust-analyzer both run the `rustfmt` they find
        # on the path, so wrapping it gives them the settings at the root
        # without a file in the repository
        rustfmtWrapped = pkgs.harasPackages.makeBubblewrapWrapper {
          name = "rustfmt";
          package = rust.overrideAttrs ({ meta.mainProgram = "rustfmt"; });
          files = {
            "rustfmt.toml" = {
              mode = "ro";
              source = rustfmtConfig;
            };
          };
        };

        cspellWrapped = pkgs.harasPackages.makeBubblewrapWrapper {
          name = "cspell";
          package = pkgs.cspell;
        };

        hxWrapped = pkgs.harasPackages.makeBubblewrapWrapper {
          name = "hx";
          package = pkgs.helix;
          # NOTE: an editor stops when it reads the terminal from another process
          # group
          nixpakModule.bubblewrap.sharePgid = true;
          files = {
            "~/.cache/helix" = {
              mode = "rw";
            };
            ".helix/languages.toml" = {
              mode = "ro";
              source = helixLanguagesToml;
            };
          };
        };

        external = [
          pkgs.nil
          pkgs.fd
          pkgs.mdbook
          pkgs.yaml-language-server
          pkgs.vscode-langservers-extracted
          pkgs.markdownlint-cli
          pkgs.markdown-link-check
          pkgs.marksman
          pkgs.release-plz
          pkgs.cargo-edit
          pkgs.mount
          pkgs.util-linux
        ];
      in
      {
        name = "cryl-dev-shell";

        packages = [
          rustfmtWrapped
          rust
          tools
          nixfmtWrapped
          prettierWrapped
          taploWrapped
          cspellWrapped
          hxWrapped
        ]
        ++ external;

        bwrap.files = {
          "cspell.yaml".source = cspellConfig;
        };

        git = {
          enable = true;
          ignore = {
            templates = [
              "Nix"
              "Rust"
            ];
            patterns = ''
              # Repository

              .env
              docs/book
            '';
          };
          attributes = ''
            * text=auto eol=lf
          '';
        };

        direnv = {
          enable = true;
          extra = "dotenv_if_exists .env";
        };

        editorconfig = {
          enable = true;
          settings."*" = {
            end_of_line = "lf";
            charset = "utf-8";
            max_line_length = 80;
            indent_style = "space";
            indent_size = 2;
            tab_width = 2;
            insert_final_newline = true;
            trim_trailing_whitespace = true;
          };
        };

        languages = {
          servers = {
            nil.command = "nil";

            rust-analyzer = {
              command = "rust-analyzer";
              config = {
                inlayHints.bindingModeHints.enable = false;
                inlayHints.closingBraceHints.minLines = 10;
                inlayHints.closureReturnTypeHints.enable = "with_block";
                inlayHints.discriminantHints.enable = "fieldless";
                inlayHints.lifetimeElisionHints.enable = "skip_trivial";
                inlayHints.typeHints.hideClosureInitialization = false;
                procMacro.enable = true;
                cargo.features = "all";
                check.features = "all";
              };
            };

            taplo = {
              command = "taplo";
              arguments = [
                "lsp"
                "stdio"
              ];
            };

            yaml-language-server = {
              command = "yaml-language-server";
              arguments = [ "--stdio" ];
            };

            marksman = {
              command = "marksman";
              arguments = [ "server" ];
            };

            vscode-json-language-server = {
              command = "vscode-json-language-server";
              arguments = [ "--stdio" ];
              config = {
                provideFormatter = true;
                format.enable = true;
                json.validate.enable = true;
              };
            };
          };

          languages = {
            nix = {
              servers = [ "nil" ];
              formatter = {
                command = lib.getExe pkgs.nixfmt;
                arguments = [
                  "--width"
                  "80"
                  "--filename"
                  "%{buffer_name}"
                ];
              };
            };

            rust.servers = [ "rust-analyzer" ];

            toml.servers = [ "taplo" ];

            yaml = {
              servers = [ "yaml-language-server" ];
              formatter = {
                command = lib.getExe pkgs.prettier;
                arguments = [
                  "--config"
                  (builtins.toString prettierConfig)
                  "--parser"
                  "yaml"
                ];
              };
            };

            json = {
              servers = [ "vscode-json-language-server" ];
              formatter = {
                command = lib.getExe pkgs.prettier;
                arguments = [
                  "--config"
                  (builtins.toString prettierConfig)
                  "--parser"
                  "json"
                ];
              };
            };

            markdown = {
              servers = [ "marksman" ];
              formatter = {
                command = lib.getExe pkgs.prettier;
                arguments = [
                  "--config"
                  (builtins.toString prettierConfig)
                  "--parser"
                  "markdown"
                ];
              };
            };
          };
        };

        license = {
          enable = true;
          spdx = "MIT";
          path = "LICENSE.md";
          attrs = {
            "<year>" = "2026";
            "<copyright holders>" = "haras-unicorn";
          };
        };

        codeOfConduct.contributorCovenant = {
          enable = true;
          path = "CODE_OF_CONDUCT.md";
        };

        contributing = {
          enable = true;
          path = "CONTRIBUTING.md";
          text = ''
            # Contributing

            Enter the dev shell:

            ```sh
            nix develop
            # or
            direnv allow
            ```

            `cryl` is written in [Rust] and the repository is a Cargo workspace
            with the crates in `src`. The Nix flake module, the test module and
            the packaging are in `src/nix`, and the documentation is in `docs`.

            Run `dev format` and `dev check` before opening a PR. `dev check`
            runs clippy, the tests, the schema check and the static linking
            check, and `dev check-links` checks the Markdown links because it
            needs the network. See [AGENTS.md](AGENTS.md) for the repository
            conventions.

            [Rust]: https://rust-lang.org
          '';
        };

        file.".release-plz.toml".text = ''
          [[package]]
          name = "cryl"
          changelog_path = "./CHANGELOG.md"
        '';

        file.".cargo/config.toml".source = "${vendor}/config.toml";

        file."docs/flake-or-test-submodule.md".text =
          builtins.readFile
            self.packages.${system}.cryl-docs-flake-or-test-submodule;

        file."docs/nixos-or-home-submodule.md".text =
          builtins.readFile
            self.packages.${system}.cryl-docs-nixos-or-home-submodule;

        cli.commands = {
          schema = {
            description = "Regenerate the committed specification schema.";
            packages = [ rust ];
            commands = "cargo run --quiet --bin cryl -- schema > assets/schema.json";
          };

          docs = {
            description = "Build the documentation.";
            packages = [ pkgs.nix ];
            commands = ''nix build ".#cryl-docs" --no-link --print-out-paths'';
          };

          check-links = {
            description = "Check Markdown links.";
            packages = [
              pkgs.fd
              pkgs.markdown-link-check
            ];
            commands = ''
              fd --glob '*.md' . -0 | xargs -0 -r markdown-link-check \
                --config ${markdownLinkCheckConfig} \
                --quiet
            '';
          };
        };

        workflows = {
          check = {
            on.pull_request = { };
            installable = null;
            steps = [
              { run = "nix flake check --show-trace --print-build-logs --keep-going"; }
            ];
          };

          docs = {
            on.push.branches = [ "main" ];
            permissions = {
              contents = "read";
              "id-token" = "write";
              pages = "write";
            };
            installable = ".#cryl-docs";
            steps = [
              {
                uses = "actions/upload-pages-artifact@v3";
                "with".path = "./result";
              }
              { uses = "actions/deploy-pages@v4"; }
            ];
          };

          build = {
            on.push.tags = [ "v[0-9]+.*" ];
            permissions.contents = "write";
            matrix.os = [
              "ubuntu-latest"
              "ubuntu-24.04-arm"
            ];
            installable = ".#cryl-unwrapped";
            steps = [
              {
                run = ''
                  asset="cryl-$(uname -m)-linux"
                  mkdir -p release
                  cp -L result/bin/cryl "release/$asset"
                  tar -czf "$asset.tar.gz" -C release "$asset"
                '';
              }
              {
                env.GH_TOKEN = "\${{ secrets.GITHUB_TOKEN }}";
                run = ''
                  gh release upload "$GITHUB_REF_NAME" \
                    "cryl-$(uname -m)-linux.tar.gz" --clobber
                '';
              }
            ];
          };

          release = {
            on.push.branches = [ "main" ];
            permissions = {
              contents = "write";
              "pull-requests" = "write";
            };
            installNix = false;
            cachix = null;
            installable = null;
            steps = [
              { uses = "dtolnay/rust-toolchain@stable"; }
              {
                uses = "MarcoIeni/release-plz-action@v0.5";
                env = {
                  GITHUB_TOKEN = "\${{ secrets.RELEASE_PLZ_TOKEN }}";
                  CARGO_REGISTRY_TOKEN = "\${{ secrets.CARGO_REGISTRY_TOKEN }}";
                };
              }
            ];
          };
        };

        check.checks = {
          cspell = {
            packages = [ cspellWrapped ];
            commands = "cspell lint . --no-progress";
          };

          markdownlint = {
            packages = [ pkgs.markdownlint-cli ];
            commands = ''
              markdownlint --config ${markdownlintConfig} --ignore-path .gitignore --ignore CHANGELOG.md --ignore LICENSE.md .
            '';
          };

          lint = {
            packages = [
              rust
              pkgs.stdenv.cc
            ];
            commands = ''
              ${cargoSetup}
              cargo clippy -- -D warnings
            '';
          };

          test = {
            podman = {
              enable = true;
              images = [ pkgs.harasPackages.image-openbao-2 ];
            };
            packages = [
              rust
              tools
              pkgs.stdenv.cc
            ];
            commands = ''
              ${cargoSetup}
              SSL_CERT_FILE=${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt \
                TMPDIR=/dev/shm \
                cargo test
            '';
          };

          schema = {
            packages = [
              rust
              pkgs.stdenv.cc
              pkgs.diffutils
            ];
            commands = ''
              ${cargoSetup}
              cargo run --quiet --bin cryl -- schema | diff assets/schema.json -
            '';
          };

          static = {
            packages = [
              rust
              pkgs.stdenv.cc
              pkgs.file
            ];
            commands = ''
              ${cargoSetup}
              CARGO_BUILD_RUSTFLAGS="-C target-feature=+crt-static" \
                cargo build --bin cryl --target ${staticTarget}
              bin="target/${staticTarget}/debug/cryl"
              file -b "$bin"
              status=0
              file -b "$bin" \
                | grep -qE "statically linked|static-pie linked" || status=1
              if ${lib.getBin pkgs.glibc}/bin/ldd "$bin" 2>&1 | grep -q '=>'; then
                status=1
              fi
              test "$status" -eq 0
            '';
          };

          nil = {
            packages = [
              pkgs.fd
              pkgs.nil
            ];
            commands = ''
              status=0
              output="$(fd --glob '*.nix' . -0 | xargs -0 -r nil diagnostics 2>&1)" || status=$?
              if [ -n "$output" ]; then
                printf '%s\n' "$output" >&2
                status=1
              fi
              test "$status" -eq 0
            '';
          };
        };

        format.formatters = {
          nixfmt = {
            packages = [ nixfmtWrapped ];
            command = "nixfmt";
            options = [
              "--width"
              "80"
            ];
            includes = [ "*.nix" ];
          };

          taplo = {
            packages = [ taploWrapped ];
            command = "taplo";
            options = [ "format" ];
            includes = [ "*.toml" ];
          };

          rustfmt = {
            packages = [ rustfmtWrapped ];
            command = "rustfmt";
            options = [
              "--edition"
              "2024"
            ];
            includes = [ "*.rs" ];
          };

          prettier = {
            packages = [ prettierWrapped ];
            command = "prettier";
            options = [
              "--write"
              "--config"
              (builtins.toString prettierConfig)
            ];
            includes = [
              "*.json"
              "*.md"
              "*.yaml"
              "*.yml"
            ];
            excludes = [
              "flake.lock"
              "assets/schema.json"
              "CHANGELOG.md"
              "LICENSE.md"
            ];
          };
        };
      };
  };
}
