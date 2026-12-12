{
  inputs,
  lib,
  selfLib,
  ...
}:

let
  specification = {
    generations = [
      {
        generator = "text";
        arguments = {
          text = "Hello from cryl!";
          name = "secret";
        };
      }
    ];
  };

  makeMachine =
    {
      config,
      hostName,
      secrets,
    }:
    inputs.nixpkgs.lib.nixosSystem {
      modules = [
        inputs.sops-nix.nixosModules.sops
        config.flake.nixosModules.cryl
        {
          nixpkgs.hostPlatform = "x86_64-linux";
          networking.hostName = hostName;
          system.stateVersion = "26.11";

          cryl.enable = true;
          cryl.specification = specification;
          cryl.sops.secrets = secrets;
        }
      ];
    };

  downstream = inputs.haraspkgs.lib.makeFlake {
    inherit inputs;
    modules = [
      selfLib.cryl.modules.flake
      (
        { config, ... }:
        {
          cryl.enable = true;

          flake.nixosConfigurations.mapped = makeMachine {
            inherit config;
            hostName = "mapped";
            secrets.map = {
              secret = "relative/secret";
            };
          };

          flake.nixosConfigurations.listed = makeMachine {
            inherit config;
            hostName = "listed";
            secrets.list = [ "relative/secret" ];
          };
        }
      )
    ];
  };

in
{
  self.unitTests.flake-module = {
    test-nixos-module-exported = {
      expr = downstream.nixosModules ? cryl;
      expected = true;
    };

    test-cryl-output-has-specification-per-configuration = {
      expr = builtins.attrNames downstream.cryl.specifications;
      expected = [
        "default"
        "listed"
        "mapped"
      ];
    };
  };

  perSystem =
    { system, ... }:
    {
      self.unitTests.flake-module-system = {
        test-sops-map-secrets-accept-relative-strings = {
          expr = builtins.isString downstream.packages.${system}.cryl-mapped.drvPath;
          expected = true;
        };

        test-sops-list-secrets-accept-relative-strings = {
          expr = builtins.isString downstream.packages.${system}.cryl-listed.drvPath;
          expected = true;
        };

        test-package-per-specification = {
          expr = builtins.attrNames (
            lib.filterAttrs (
              name: _: lib.hasPrefix "cryl-" name
            ) downstream.packages.${system}
          );
          expected = [
            "cryl-default"
            "cryl-listed"
            "cryl-mapped"
          ];
        };
      };
    };
}
