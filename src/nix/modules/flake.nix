{
  inputs,
  self,
  config,
  selfLib,
  ...
}:

let
  crylSelf = self;

  crylSystems = config.systems;

  flakeModule =
    {
      self,
      lib,
      config,
      options,
      ...
    }:
    let
      flakeConfig = config;
    in
    {
      options = {
        cryl = lib.mkOption {
          type = lib.types.submodule (
            { lib, config, ... }:
            {
              imports = [
                selfLib.cryl.submodules.flakeOrTest
              ];

              options = {
                packages = lib.mkOption {
                  type = lib.types.attrsOf lib.types.package;
                  default = builtins.listToAttrs (
                    builtins.map (system: {
                      name = system;
                      value = crylSelf.packages.${system}.cryl;
                    }) crylSystems
                  );
                  defaultText = lib.literalExpression ''
                    builtins.listToAttrs (
                      builtins.map (system: {
                        name = system;
                        value = crylSelf.packages.''${system}.cryl;
                      }) config.systems
                    )
                  '';
                  description = "Cryl packages to use per system to run specifications";
                };
              };

              config = {
                nixosConfigurations = builtins.mapAttrs (_: nixos: nixos.config) (
                  flakeConfig.flake.nixosConfigurations or { }
                );
                defaultSandboxed = true;
              };
            }
          );
          default = { };
          description = "Cryl output for this flake";
        };
      };

      config = lib.mkMerge [
        { flake.cryl = config.cryl; }
        (lib.mkIf config.cryl.enable {
          flake.nixosModules.cryl =
            {
              lib,
              config,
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

                  sops.defaultPath = "sops/${config.networking.hostName}.yaml";
                  sops.age.defaultPath = "age/${config.networking.hostName}.txt";
                  sops.age.defaultExport = false;
                };
                default = { };
                description = "Cryl config for this nixos configuration";
              };

              config = lib.mkIf cfg.enable (
                if !(options ? sops) then
                  { }
                else
                  {
                    sops.defaultSopsFile = "${self}/${cfg.sops.path}";
                  }
              );
            };

          perSystem =
            {
              lib,
              pkgs,
              system,
              ...
            }:
            {
              packages = lib.mapAttrs' (
                name: value:
                let
                  specification = pkgs.writers.writeTOML "${name}-cryl-specification.toml" value;
                in
                {
                  name = "cryl-${name}";
                  value = pkgs.writeShellApplication {
                    name = "cryl-${name}";
                    runtimeInputs = [
                      config.cryl.packages.${system}
                      inputs.haraspkgs.packages.${system}.flake-root
                    ];
                    text = ''
                      export out="$(flake-root)"
                      ${config.cryl.shellInvocationForPath} "$@" ${specification}
                    '';
                  };
                }
              ) config.cryl.specifications;
            };
        })
        (
          if !((options.flake.type.getSubOptions [ "flake" ]) ? homeModules) then
            { }
          else
            {
              flake.homeModules.cryl =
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
                        if osConfig ? cryl && osConfig.cryl.enable && osConfig.cryl.sops.enable then
                          osConfig.cryl.sops.path
                        else
                          "sops/${osConfig.networking.hostName}-${config.home.username}.yaml";

                      sops.age.defaultPath =
                        if osConfig ? cryl && osConfig.cryl.enable && osConfig.cryl.sops.enable then
                          osConfig.cryl.sops.age.path
                        else
                          "age/${osConfig.networking.hostName}-${config.home.username}.txt";

                      sops.age.defaultExport = false;
                    };
                    default = { };
                    description = "Cryl config for this home configuration";
                  };

                  config = lib.mkIf cfg.enable (
                    if !(options ? sops) then
                      { }
                    else
                      {
                        sops.defaultSopsFile = "${self}/${cfg.sops.path}";
                      }
                  );
                };
            }
        )
      ];
    };
in
{
  self.lib.cryl.modules.flake = flakeModule;

  self.flakeModules.cryl = {
    self = false;
    flake = true;
    value = flakeModule;
  };
}
