{
  inputs,
  lib,
  selfLib,
  ...
}:

{
  self.lib.cryl.submodules.specification =
    { lib, ... }:
    {
      options = {
        state = lib.mkOption {
          type = lib.types.either lib.types.str (lib.types.attrsOf lib.types.str);
          default = "cryl-state.toml";
          description = ''
            State file of the steps that make secrets and do not have their own
            `state`: a path relative to the working directory of the step, or
            an attrset with the `path` and the `format` of the file. Nothing
            keeps it from one run to the next here, so every run makes all the
            secrets, unless the steps import and export it.
          '';
        };

        steps = lib.mkOption {
          type = lib.types.listOf lib.types.raw;
          default = [ ];
          description = ''
            Steps of the specification, run in order. Each step is an attrset
            with the name of the step in `step` and its arguments next to it.
          '';
        };
      };
    };

  self.lib.cryl.submodules.nixosOrHome =
    { lib, config, ... }:
    {
      options = {
        enable = lib.mkEnableOption "cryl";

        steps = lib.mkOption {
          type = lib.types.listOf lib.types.raw;
          default = [ ];
          description = ''
            Cryl steps for this nixos configuration or home configuration, run
            in order. Each step is an attrset with the name of the step in
            `step` and its arguments next to it.
          '';
        };

        sops = {
          enable = lib.mkOption {
            type = lib.types.bool;
            default = true;
            description = ''
              Whether to generate an age key and a SOPS file of the secrets, and
              export them. Without it, a home configuration never shares the
              SOPS file of its nixos configuration.
            '';
          };

          factory = lib.mkOption {
            type = lib.types.functionTo (lib.types.listOf lib.types.raw);
            default = { steps, sops }: steps ++ sops;
            defaultText = lib.literalExpression "{ steps, sops }: steps ++ sops";
            description = ''
              Makes the steps of the specification from `steps`, the steps of
              this configuration, and `sops`, the steps that generate the age
              key and the SOPS file and export them. `sops` is empty when
              SOPS is off. The default runs the SOPS steps last.

              A home configuration that shares the SOPS file of its nixos
              configuration runs inside the factory of the nixos configuration
              and not its own.
            '';
          };

          private = lib.mkOption {
            type = lib.types.str;
            default = "sops-private";
            description = "Name of the generated decrypted SOPS file";
          };

          public = lib.mkOption {
            type = lib.types.str;
            default = "sops-public";
            description = "Name of the generated encrypted SOPS file";
          };

          path = lib.mkOption (
            {
              type = lib.types.str;
              description = ''
                Encrypted SOPS file location relative to the root of the output.
                For tests relative to the root of the generated SOPS package
                and for flakes relative to the flake root.
              '';
            }
            // (
              if config.sops.defaultPath != null then
                { default = config.sops.defaultPath; }
              else
                { }
            )
          );

          secrets = lib.mkOption {
            type = lib.types.attrTag {
              flat = lib.mkOption {
                type = selfLib.cryl.types.literal null;
                default = null;
                description = "Flat listing type";
              };
              deep = lib.mkOption {
                type = selfLib.cryl.types.literal null;
                default = null;
                description = "Deep listing type";
              };
              list = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                description = "List listing type";
              };
              map = lib.mkOption {
                type = lib.types.attrsOf lib.types.str;
                default = { };
                description = "Map listing type";
              };
            };
            default = {
              deep = null;
            };
            description = "SOPS secrets listing";
          };

          defaultPath = lib.mkOption {
            type = lib.types.nullOr lib.types.str;
            default = null;
            internal = true;
          };

          age = {
            private = lib.mkOption {
              type = lib.types.str;
              default = "age-private";
              description = "Name of the generated private age key";
            };

            public = lib.mkOption {
              type = lib.types.str;
              default = "age-public";
              description = "Name of the generated public age key";
            };

            export = lib.mkOption {
              type = lib.types.bool;
              default = config.sops.age.defaultExport;
              defaultText = lib.literalMD "`true` for tests and `false` for flakes";
              description = "Whether to export the private SOPS age file";
            };

            path = lib.mkOption (
              {
                type = lib.types.str;
                description = ''
                  Age private key location relative to the root of the output.
                  For tests relative to the root of the generated SOPS package
                  and for flakes relative to the flake root.
                  Make sure to add this path to gitignore.
                '';
              }
              // (
                if config.sops.age.defaultPath != null then
                  { default = config.sops.age.defaultPath; }
                else
                  { }
              )
            );

            defaultExport = lib.mkOption {
              type = lib.types.bool;
              default = false;
              internal = true;
            };

            defaultPath = lib.mkOption {
              type = lib.types.nullOr lib.types.str;
              default = null;
              internal = true;
            };
          };
        };
      };
    };

  self.lib.cryl.submodules.flakeOrTest =
    { lib, config, ... }:
    let
      inWorkingDirectory =
        name: steps:
        [
          {
            step = "working-directory";
            path = name;
          }
        ]
        ++ steps
        ++ [
          {
            step = "working-directory";
            path = "..";
          }
        ];

      eachInWorkingDirectory =
        stepsByName:
        builtins.concatLists (lib.mapAttrsToList inWorkingDirectory stepsByName);

      sopsListing =
        secrets:
        let
          type = builtins.head (builtins.attrNames secrets);
        in
        {
          inherit type;
        }
        // lib.optionalAttrs (type == "map" || type == "list") {
          value = secrets.${type};
        };

      sopsSteps =
        crylConfig:
        lib.optionals crylConfig.sops.enable [
          {
            step = "age-key";
            private = crylConfig.sops.age.private;
            public = crylConfig.sops.age.public;
          }
          {
            step = "sops";
            direction = "export";
            keys = [ crylConfig.sops.age.public ];
            private = crylConfig.sops.private;
            public = crylConfig.sops.public;
            secrets = sopsListing crylConfig.sops.secrets;
          }
          {
            step = "copy";
            direction = "export";
            path = "$out";
            listing = {
              type = "map";
              value = {
                ${crylConfig.sops.path} = crylConfig.sops.public;
              }
              // lib.optionalAttrs crylConfig.sops.age.export {
                ${crylConfig.sops.age.path} = crylConfig.sops.age.private;
              };
            };
          }
        ];

      specificationOf = crylConfig: steps: {
        steps = crylConfig.sops.factory {
          inherit steps;
          sops = sopsSteps crylConfig;
        };
      };

      shares =
        machineCrylConfig: userCrylConfig:
        machineCrylConfig.sops.enable
        && userCrylConfig.sops.enable
        && userCrylConfig.sops.path == machineCrylConfig.sops.path;

      machineCrylConfigs = builtins.mapAttrs (_: machine: machine.cryl) (
        lib.filterAttrs (
          _: machine: machine ? cryl && machine.cryl.enable
        ) config.nixosConfigurations
      );

      userCrylConfigsPerMachine = builtins.mapAttrs (
        _: machine:
        builtins.mapAttrs (_: user: user.cryl) (
          lib.filterAttrs (_: user: user ? cryl && user.cryl.enable) (
            machine.home-manager.users or { }
          )
        )
      ) config.nixosConfigurations;

      sharesWithItsMachine =
        machineName: userCrylConfig:
        machineCrylConfigs ? ${machineName}
        && shares machineCrylConfigs.${machineName} userCrylConfig;

      # NOTE: the users that share the SOPS file of their machine run in a
      # working directory named after them, so their secrets are prefixed
      # with "<user>-" in the SOPS file
      machineSpecifications = builtins.mapAttrs (
        machineName: machineCrylConfig:
        let
          sharingUsers = lib.filterAttrs (
            _: sharesWithItsMachine machineName
          ) userCrylConfigsPerMachine.${machineName};
        in
        specificationOf machineCrylConfig (
          machineCrylConfig.steps
          ++ eachInWorkingDirectory (builtins.mapAttrs (_: user: user.steps) sharingUsers)
        )
      ) machineCrylConfigs;

      userSpecifications = lib.concatMapAttrs (
        machineName: userCrylConfigs:
        lib.mapAttrs'
          (
            userName: userCrylConfig:
            lib.nameValuePair "${machineName}-${userName}" (
              specificationOf userCrylConfig userCrylConfig.steps
            )
          )
          (
            lib.filterAttrs (
              _: user: !(sharesWithItsMachine machineName user)
            ) userCrylConfigs
          )
      ) userCrylConfigsPerMachine;

      crylSpecifications = machineSpecifications // userSpecifications;
    in
    {
      options = {
        enable = lib.mkEnableOption "cryl";

        specifications = lib.mkOption {
          type = lib.types.attrsOf (
            lib.types.submodule selfLib.cryl.submodules.specification
          );
          default = { };
          description = "Cryl specification attrset";
        };

        sandboxed = lib.mkOption {
          type = lib.types.bool;
          default = config.defaultSandboxed;
          defaultText = lib.literalMD "`true` for flakes, `false` for tests";
          description = "Whether to run cryl sandboxed";
        };

        extraArgs = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          description = ''
            Extra cryl arguments, passed whether it runs sandboxed or not. They
            are escaped for the shell, so `$out` stays as it is.
          '';
        };

        sandboxArgs = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          description = ''
            Extra cryl arguments, passed only when it runs sandboxed, for
            example `--ro-binds` or `--tools`. They come after the arguments
            that bind `$out`, and are escaped for the shell like `extraArgs`.
          '';
        };

        shellInvocationForPath = lib.mkOption {
          type = lib.types.str;
          internal = true;
        };

        nixosConfigurations = lib.mkOption {
          type = lib.types.attrsOf lib.types.raw;
          internal = true;
        };

        defaultSandboxed = lib.mkOption {
          type = lib.types.bool;
          internal = true;
        };
      };

      config = {
        shellInvocationForPath = lib.mkIf config.enable (
          let
            sandboxArgs =
              if config.sandboxed then
                [
                  "--binds"
                  "$out"
                  "--env"
                  "out"
                ]
                ++ builtins.map lib.escapeShellArg config.sandboxArgs
              else
                [ "--nosandbox" ];
            extraArgs = builtins.map lib.escapeShellArg config.extraArgs;
          in
          lib.concatStringsSep " " (
            [
              "cryl"
              "path"
              "--envsubst"
            ]
            ++ sandboxArgs
            ++ extraArgs
          )
        );

        specifications = lib.mkIf config.enable (
          lib.mkMerge [
            crylSpecifications
            {
              default.steps = eachInWorkingDirectory (
                builtins.mapAttrs (_: specification: specification.steps) crylSpecifications
              );
            }
          ]
        );
      };
    };

  self.lib.cryl.submodules.test =
    let
      stateVersion = "26.11";
    in
    {
      imports = [ selfLib.cryl.modules.test ];

      node.pkgsReadOnly = false;

      nodeDefaults.virtualisation.graphics = false;

      defaults = {
        imports = [
          inputs.home-manager.nixosModules.default
          inputs.sops-nix.nixosModules.sops
        ];

        system.stateVersion = stateVersion;

        home-manager.sharedModules = [
          inputs.sops-nix.homeManagerModules.sops
          {
            home.stateVersion = stateVersion;
          }
        ];
      };
    };

  self.lib.cryl.types.literal =
    value:
    lib.types.mkOptionType {
      name = "literal";
      description = "literal value '${builtins.toString value}'";
      descriptionClass = "noun";
      check = toCheck: toCheck == value;
      merge = lib.options.mergeOneOption;
    };
}
