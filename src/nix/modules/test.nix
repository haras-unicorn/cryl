{ self, selfLib, ... }:

let
  testModule =
    {
      nodes,
      containers,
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
                    default = builtins.attrNames config.specifications;
                    defaultText = lib.literalMD "all of the specifications";
                    description = ''
                      Specifications to run as part of the build command for the
                      SOPS files package, each in a directory of its own.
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
                nixosConfigurations = nodes // containers;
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
            invocation =
              name:
              let
                specification =
                  pkgs.writers.writeTOML "${name}-cryl-specification.toml"
                    cfg.rendered.${name};
                directory = lib.escapeShellArg "run-${name}";
              in
              ''
                mkdir ${directory}
                (cd ${directory} && ${cfg.shellInvocationForPath} ${specification})
              '';
          in
          pkgs.runCommand "cryl-sops-package"
            {
              nativeBuildInputs = [ cfg.package ];
            }
            ''
              mkdir -p $out
              ${lib.concatMapStrings invocation cfg.sops.specifications}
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
            hostName = config.networking.hostName;
            agePath = "age/${hostName}.txt";
          in
          {
            options.cryl = lib.mkOption {
              type = lib.types.submodule (
                { config, ... }:
                {
                  imports = [
                    selfLib.cryl.submodules.nixosOrHome
                    selfLib.cryl.submodules.testAge
                  ];

                  sops.path = lib.mkDefault "sops/${hostName}.yaml";

                  exports = lib.mkIf config.sops.enable {
                    ${agePath} = config.sops.age.private;
                  };
                }
              );
              default = { };
              description = "Cryl config for this node";
            };

            config = lib.mkMerge [
              (
                if !(options ? sops) then
                  { }
                else
                  lib.mkMerge [
                    {
                      sops.age.keyFile = lib.mkIf (cfg.sops.age.keyFile != null) cfg.sops.age.keyFile;
                    }
                    (lib.mkIf (cfg.enable && cfg.sops.enable) {
                      sops.validateSopsFiles = false;
                      sops.defaultSopsFile = "${sopsPackage}/${cfg.sops.path}";
                      sops.age.keyFile = lib.mkForce "/etc/sops/age.txt";
                      environment.etc."sops/age.txt".source = "${sopsPackage}/${agePath}";
                    })
                  ]
              )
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

                          hostName = osConfig.networking.hostName;

                          userName = config.home.username;

                          machineHasSops =
                            osConfig ? cryl && osConfig.cryl.enable && osConfig.cryl.sops.enable;

                          agePathFor =
                            sopsPath:
                            if machineHasSops && sopsPath == osConfig.cryl.sops.path then
                              "age/${hostName}.txt"
                            else
                              "age/${hostName}-${userName}.txt";
                        in
                        {
                          options.cryl = lib.mkOption {
                            type = lib.types.submodule (
                              { config, ... }:
                              {
                                imports = [
                                  selfLib.cryl.submodules.home
                                  selfLib.cryl.submodules.testAge
                                ];

                                sops.path = lib.mkDefault (
                                  if machineHasSops then
                                    osConfig.cryl.sops.path
                                  else
                                    "sops/${hostName}-${userName}.yaml"
                                );

                                exports = lib.mkIf config.sops.enable {
                                  ${agePathFor config.sops.path} = config.sops.age.private;
                                };
                              }
                            );
                            default = { };
                            description = "Cryl config for this home configuration";
                          };

                          config =
                            if !(options ? sops) then
                              { }
                            else
                              lib.mkMerge [
                                {
                                  sops.age.keyFile = lib.mkIf (cfg.sops.age.keyFile != null) cfg.sops.age.keyFile;
                                }
                                (lib.mkIf (cfg.enable && cfg.sops.enable) {
                                  sops.validateSopsFiles = false;
                                  sops.defaultSopsFile = "${sopsPackage}/${cfg.sops.path}";
                                  sops.age.keyFile = lib.mkForce "${config.xdg.dataHome}/sops/age.txt";
                                  xdg.dataFile."sops/age.txt".source =
                                    "${sopsPackage}/${agePathFor cfg.sops.path}";
                                })
                              ];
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
