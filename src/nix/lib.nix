{
  inputs,
  lib,
  selfLib,
  ...
}:

{
  # TODO: add extra args and sandbox stuff here too
  # TODO: generate from schema
  self.lib.cryl.submodules.specification =
    { lib, ... }:
    {
      options = {
        imports = lib.mkOption {
          type = lib.types.listOf lib.types.raw;
          default = [ ];
          description = ''
            Cryl imports specification value.
          '';
        };

        generations = lib.mkOption {
          type = lib.types.listOf lib.types.raw;
          default = [ ];
          description = ''
            Cryl generations specification value.
          '';
        };

        exports = lib.mkOption {
          type = lib.types.listOf lib.types.raw;
          default = [ ];
          description = ''
            Cryl exports specification value.
          '';
        };
      };
    };

  self.lib.cryl.submodules.nixosOrHome =
    { lib, config, ... }:
    {
      options = {
        enable = lib.mkEnableOption "cryl";

        specification = lib.mkOption {
          type = lib.types.submodule selfLib.cryl.submodules.specification;
          default = { };
          description = ''
            Cryl specification for this nixos configuration or home configuration.
          '';
        };

        sops = {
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
                type = lib.types.listOf lib.types.path;
                default = [ ];
                description = "List listing type";
              };
              map = lib.mkOption {
                type = lib.types.attrsOf lib.types.path;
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
      nixosConfigurations = config.nixosConfigurations;

      # NOTE: this prefixes sops keys with "<user>-" for users that
      # share a sops file with nixos configurations
      # and should be documented properly
      mergeCrylConfigAttrsetToSpecificationAttrInSeparateWorkingDirectories =
        crylSpecAttrset: attr: tag:
        builtins.concatMap (
          { name, value }:
          [
            {
              ${tag} = "working-directory";
              arguments.path = name;
            }
          ]
          ++ value.${attr}
          ++ [
            {
              ${tag} = "working-directory";
              arguments.path = "..";
            }
          ]
        ) (lib.attrsToList crylSpecAttrset);

      nixosConfigurationsWithCryl = lib.filterAttrs (
        _: nixosConfiguration:
        nixosConfiguration ? cryl && nixosConfiguration.cryl.enable
      ) nixosConfigurations;

      nixosConfigurationCrylConfig = builtins.mapAttrs (
        _: nixosConfiguration: nixosConfiguration.config.cryl
      ) nixosConfigurationsWithCryl;

      userCrylConfigsPerNixosConfigurationName = builtins.mapAttrs (
        nixosConfigurationName: nixosConfiguration:
        builtins.mapAttrs (_: userHomeManagerConfig: userHomeManagerConfig.cryl) (
          lib.filterAttrs
            (
              _: userHomeManagerConfig:
              userHomeManagerConfig ? cryl && userHomeManagerConfig.cryl.enable
            )
            (
              if nixosConfiguration.config ? home-manager then
                nixosConfiguration.config.home-manager.users
              else
                { }
            )
        )
      ) nixosConfigurations;

      nixosConfigurationCrylConfigsWithUsersWithSameSopsPath = builtins.mapAttrs (
        nixosConfigurationName: nixosConfigurationCrylConfig:
        let
          userCrylSpecsInConfigsWithSameSopsPath =
            builtins.mapAttrs (_: config: config.specification)
              (
                lib.filterAttrs (
                  _: userCrylConfig:
                  userCrylConfig.sops.path == nixosConfigurationCrylConfig.sops.path
                ) userCrylConfigsPerNixosConfigurationName.${nixosConfigurationName}
              );
        in
        {
          specification = {
            imports =
              nixosConfigurationCrylConfig.specification.imports
              ++ (mergeCrylConfigAttrsetToSpecificationAttrInSeparateWorkingDirectories
                userCrylSpecsInConfigsWithSameSopsPath
                "imports"
                "importer"
              );
            generations =
              nixosConfigurationCrylConfig.specification.generations
              ++ (mergeCrylConfigAttrsetToSpecificationAttrInSeparateWorkingDirectories
                userCrylSpecsInConfigsWithSameSopsPath
                "generations"
                "generator"
              );
            exports =
              nixosConfigurationCrylConfig.specification.exports
              ++ (mergeCrylConfigAttrsetToSpecificationAttrInSeparateWorkingDirectories
                userCrylSpecsInConfigsWithSameSopsPath
                "exports"
                "exporter"
              );
          };
          sops = nixosConfigurationCrylConfig.sops;
        }
      ) nixosConfigurationCrylConfig;

      userCrylConfigsWithUniqueSopsPath = lib.concatMapAttrs (
        nixosConfigurationName: userCrylConfigs:
        lib.mapAttrs'
          (user: userCrylConfig: {
            name = "${nixosConfigurationName}-${user}";
            value = userCrylConfig;
          })
          (
            lib.filterAttrs (
              name: userCrylConfig:
              !(nixosConfigurationCrylConfig ? ${nixosConfigurationName})
              || (
                userCrylConfig.sops.path
                != nixosConfigurationCrylConfig.${nixosConfigurationName}.sops.path
              )
            ) userCrylConfigs
          )
      ) userCrylConfigsPerNixosConfigurationName;

      crylSpecs =
        builtins.mapAttrs
          (_: crylConfig: {
            imports = crylConfig.specification.imports;
            generations = crylConfig.specification.generations ++ [
              {
                generator = "age-key";
                arguments = {
                  private = crylConfig.sops.age.private;
                  public = crylConfig.sops.age.public;
                };
              }
              {
                generator = "sops";
                arguments = {
                  renew = true;
                  age = crylConfig.sops.age.public;
                  private = crylConfig.sops.private;
                  public = crylConfig.sops.public;
                  secrets =
                    let
                      type = builtins.head (builtins.attrNames crylConfig.sops.secrets);
                    in
                    {
                      inherit type;
                    }
                    // (
                      if type == "map" || type == "list" then
                        { value = crylConfig.sops.secrets.${type}; }
                      else
                        { }
                    );
                };
              }
            ];
            exports = crylConfig.specification.exports ++ [
              {
                exporter = "copy";
                arguments = {
                  listing = {
                    type = "map";
                    value = {
                      ${crylConfig.sops.path} = crylConfig.sops.public;
                    }
                    // lib.optionalAttrs crylConfig.sops.age.export {
                      ${crylConfig.sops.age.path} = crylConfig.sops.age.private;
                    };
                  };
                  to = "$out";
                };
              }
            ];
          })
          (
            nixosConfigurationCrylConfigsWithUsersWithSameSopsPath
            // userCrylConfigsWithUniqueSopsPath
          );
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
          description = "Extra cryl arguments";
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
            extraArgs = lib.escapeShellArgs config.extraArgs;
            sandboxArgs =
              if config.sandboxed then "--binds $out --env out" else "--nosandbox";
          in
          "cryl path --envsubst ${sandboxArgs} ${extraArgs}"
        );

        specifications = lib.mkIf config.enable (
          lib.mkMerge [
            crylSpecs
            {
              default = {
                imports =
                  mergeCrylConfigAttrsetToSpecificationAttrInSeparateWorkingDirectories crylSpecs
                    "imports"
                    "importer";
                generations =
                  mergeCrylConfigAttrsetToSpecificationAttrInSeparateWorkingDirectories crylSpecs
                    "generations"
                    "generator";
                exports =
                  mergeCrylConfigAttrsetToSpecificationAttrInSeparateWorkingDirectories crylSpecs
                    "exports"
                    "exporter";
              };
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

      defaults = {
        imports = [
          inputs.home-manager.nixosModules.default
          inputs.sops-nix.nixosModules.sops
        ];

        virtualisation.graphics = false;

        nixpkgs.config = {
          allowUnfree = true;
        };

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
