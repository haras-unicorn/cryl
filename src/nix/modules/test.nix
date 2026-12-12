{ self, selfLib, ... }:

let
  testModule =
    {
      nodes,
      lib,
      config,
      pkgs,
      ...
    }:
    let
      cfg = config.cryl;

      testConfig = config;
    in
    {
      options = {
        cryl = lib.mkOption {
          type = lib.types.submodule (
            {
              lib,
              config,
              ...
            }:
            {
              imports = [
                selfLib.cryl.submodules.flakeOrTest
              ];

              options = {
                package = lib.mkOption {
                  type = lib.types.package;
                  default = self.packages.${pkgs.stdenv.hostPlatform.system}.cryl;
                  defaultText = lib.literalExpression "self.packages.${pkgs.stdenv.hostPlatform.system}.cryl";
                  description = "Cryl package to use for running specifications";
                };

                sops = {
                  specifications = lib.mkOption {
                    type = lib.types.listOf (
                      lib.types.enum (builtins.attrNames config.specifications)
                    );
                    default = [ "default" ];
                    description = ''
                      Specifications to run as part of the build command for the SOPS files package.
                    '';
                  };

                  package = lib.mkOption {
                    type = lib.types.package;
                    readOnly = true;
                    description = ''
                      Generated SOPS files package.
                    '';
                  };
                };
              };

              config = {
                # NOTE: a node is already its own config, and `.config` on it is
                # the deprecated alias, so the node is wrapped
                nixosConfigurations = lib.mapAttrs (_: node: { config = node; }) nodes;
                defaultSandboxed = false;
              };
            }
          );
          default = { };
          description = "Cryl output for this test";
        };
      };

      config = {
        cryl.sops.package = lib.mkIf cfg.enable (
          let
            specifications = builtins.map (
              name:
              pkgs.writers.writeTOML "${name}-cryl-specification.toml"
                cfg.specifications.${name}
            ) cfg.sops.specifications;

            invocations = builtins.concatStringsSep "\n" (
              builtins.map (
                specification: "${cfg.shellInvocationForPath} ${specification}"
              ) specifications
            );
          in
          pkgs.runCommand "cryl-sops-package"
            {
              nativeBuildInputs = [ cfg.package ];
            }
            ''
              mkdir -p $out
              ${invocations}
            ''
        );

        defaults = lib.mkIf cfg.enable (
          {
            lib,
            config,
            options,
            ...
          }:
          let
            cfg = config.cryl;
            sopsPackage = testConfig.cryl.sops.package;
          in
          {
            options.cryl = lib.mkOption {
              type = lib.types.submodule {
                imports = [ selfLib.cryl.submodules.nixosOrHome ];

                sops.defaultPath = "sops/${config.networking.hostName}.yaml";
                sops.age.defaultPath = "age/${config.networking.hostName}.txt";
                sops.age.defaultExport = true;
              };
              default = { };
              description = "Cryl config for this node";
            };

            config = lib.mkMerge [
              (lib.mkIf cfg.enable (
                if !(options ? sops) then
                  { }
                else
                  {
                    sops.validateSopsFiles = false;
                    sops.defaultSopsFile = "${sopsPackage}/${cfg.sops.path}";
                    sops.age.keyFile = "/etc/sops/age.txt";
                    environment.etc."sops/age.txt".source = "${sopsPackage}/${cfg.sops.age.path}";
                  }
              ))
              (
                if !(options ? home-manager) then
                  { }
                else
                  {
                    home-manager.sharedModules = [
                      (
                        {
                          lib,
                          config,
                          osConfig,
                          options,
                          ...
                        }:
                        let
                          cfg = config.cryl;
                        in
                        {
                          options.cryl = lib.mkOption {
                            type = lib.types.submodule {
                              imports = [ selfLib.cryl.submodules.nixosOrHome ];

                              sops.defaultPath =
                                if osConfig ? cryl && osConfig.cryl.enable then
                                  osConfig.cryl.sops.path
                                else
                                  "sops/${osConfig.networking.hostName}-${config.home.username}.yaml";

                              sops.age.defaultPath =
                                if osConfig ? cryl && osConfig.cryl.enable then
                                  osConfig.cryl.sops.age.path
                                else
                                  "age/${osConfig.networking.hostName}-${config.home.username}.txt";

                              sops.age.defaultExport = true;
                            };
                            default = { };
                            description = "Cryl config for this home configuration";
                          };

                          config = lib.mkIf cfg.enable (
                            if !(options ? sops) then
                              { }
                            else
                              {
                                sops.validateSopsFiles = false;
                                sops.defaultSopsFile = "${sopsPackage}/${cfg.sops.path}";
                                sops.age.keyFile = "${config.xdg.dataHome}/sops/age.txt";
                                xdg.dataFile."sops/age.txt".source = "${sopsPackage}/${cfg.sops.age.path}";
                              }
                          );
                        }
                      )
                    ];
                  }
              )
            ];
          }
        );
      };
    };
in
{
  self.lib.cryl.modules.test = testModule;

  flake.testModules = {
    default = testModule;
    cryl = testModule;
  };
}
