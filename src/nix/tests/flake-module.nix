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
      modules,
    }:
    inputs.nixpkgs.lib.nixosSystem {
      modules = [
        inputs.sops-nix.nixosModules.sops
        inputs.home-manager.nixosModules.default
        config.flake.nixosModules.cryl
        {
          nixpkgs.hostPlatform = "x86_64-linux";
          networking.hostName = hostName;
          system.stateVersion = "26.11";
        }
      ]
      ++ modules;
    };

  withSecrets = secrets: {
    cryl.enable = true;
    cryl.specification = specification;
    cryl.sops.secrets = secrets;
  };

  withUser =
    { config, crylEnabledInOs }:
    {
      users.groups.alice = { };
      users.users.alice = {
        isNormalUser = true;
        group = "alice";
      };

      home-manager.users.alice = {
        imports = [ config.flake.homeModules.cryl ];

        home.stateVersion = "26.11";
        cryl.enable = true;
        cryl.specification = specification;
      };

      cryl.enable = crylEnabledInOs;
    };

  downstream = inputs.haraspkgs.lib.makeFlake {
    inherit inputs;
    modules = [
      inputs.home-manager.flakeModules.home-manager
      selfLib.cryl.modules.flake
      (
        { config, ... }:
        {
          cryl.enable = true;

          flake.nixosConfigurations.mapped = makeMachine {
            inherit config;
            hostName = "mapped";
            modules = [
              (withSecrets {
                map = {
                  secret = "relative/secret";
                };
              })
            ];
          };

          flake.nixosConfigurations.listed = makeMachine {
            inherit config;
            hostName = "listed";
            modules = [ (withSecrets { list = [ "relative/secret" ]; }) ];
          };

          flake.nixosConfigurations.inherited = makeMachine {
            inherit config;
            hostName = "inherited";
            modules = [
              (withUser {
                inherit config;
                crylEnabledInOs = true;
              })
            ];
          };

          flake.nixosConfigurations.separate = makeMachine {
            inherit config;
            hostName = "separate";
            modules = [
              (withUser {
                inherit config;
                crylEnabledInOs = false;
              })
            ];
          };
        }
      )
    ];
  };

  homeCrylConfig =
    machine:
    downstream.nixosConfigurations.${machine}.config.home-manager.users.alice.cryl;
in
{
  self.unitTests.flake-module = {
    test-nixos-module-exported = {
      expr = downstream.nixosModules ? cryl;
      expected = true;
    };

    test-home-module-exported = {
      expr = downstream.homeModules ? cryl;
      expected = true;
    };

    test-cryl-output-has-specification-per-configuration = {
      expr = builtins.attrNames downstream.cryl.specifications;
      expected = [
        "default"
        "inherited"
        "listed"
        "mapped"
        "separate-alice"
      ];
    };

    test-home-inherits-sops-path-from-enabled-nixos = {
      expr = (homeCrylConfig "inherited").sops.path;
      expected = "sops/inherited.yaml";
    };

    test-home-inherits-age-path-from-enabled-nixos = {
      expr = (homeCrylConfig "inherited").sops.age.path;
      expected = "age/inherited.txt";
    };

    test-home-has-own-sops-path-without-nixos = {
      expr = (homeCrylConfig "separate").sops.path;
      expected = "sops/separate-alice.yaml";
    };

    test-home-has-own-age-path-without-nixos = {
      expr = (homeCrylConfig "separate").sops.age.path;
      expected = "age/separate-alice.txt";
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
            "cryl-inherited"
            "cryl-listed"
            "cryl-mapped"
            "cryl-separate-alice"
          ];
        };
      };
    };
}
