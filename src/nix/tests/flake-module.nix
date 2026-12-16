{
  inputs,
  lib,
  selfLib,
  ...
}:

let
  steps = [
    {
      step = "text";
      text = "Hello from cryl!";
      name = "secret";
    }
  ];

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

  withSteps = {
    cryl.enable = true;
    cryl.steps = steps;
  };

  withSecrets = secrets: {
    imports = [ withSteps ];
    cryl.sops.secrets = secrets;
  };

  withUser =
    {
      config,
      crylEnabledInOs,
      sopsEnabledForUser,
    }:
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
        cryl.steps = steps;
        cryl.sops.enable = sopsEnabledForUser;
      };

      cryl.enable = crylEnabledInOs;
      cryl.steps = steps;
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

          flake.nixosConfigurations.plain = makeMachine {
            inherit config;
            hostName = "plain";
            modules = [
              withSteps
              { cryl.sops.enable = false; }
            ];
          };

          flake.nixosConfigurations.ordered = makeMachine {
            inherit config;
            hostName = "ordered";
            modules = [
              withSteps
              { cryl.sops.factory = { steps, sops }: sops ++ steps; }
            ];
          };

          flake.nixosConfigurations.inherited = makeMachine {
            inherit config;
            hostName = "inherited";
            modules = [
              (withUser {
                inherit config;
                crylEnabledInOs = true;
                sopsEnabledForUser = true;
              })
            ];
          };

          flake.nixosConfigurations.unshared = makeMachine {
            inherit config;
            hostName = "unshared";
            modules = [
              (withUser {
                inherit config;
                crylEnabledInOs = true;
                sopsEnabledForUser = false;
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
                sopsEnabledForUser = true;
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

  stepNames =
    specification:
    builtins.map (
      step: step.step
    ) downstream.cryl.specifications.${specification}.steps;

  invocationWith =
    crylConfig:
    (inputs.haraspkgs.lib.makeFlake {
      inherit inputs;
      modules = [
        selfLib.cryl.modules.flake
        {
          cryl = crylConfig // {
            enable = true;
          };
        }
      ];
    }).cryl.shellInvocationForPath;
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
        "ordered"
        "plain"
        "separate-alice"
        "unshared"
        "unshared-alice"
      ];
    };

    test-sops-steps-run-last = {
      expr = stepNames "mapped";
      expected = [
        "text"
        "age-key"
        "sops"
        "copy"
      ];
    };

    test-sops-step-exports-to-the-age-key = {
      expr =
        let
          step = lib.findFirst (
            step: step.step == "sops"
          ) null downstream.cryl.specifications.mapped.steps;
        in
        {
          inherit (step) direction keys;
        };
      expected = {
        direction = "export";
        keys = [ "age-public" ];
      };
    };

    test-sops-off-has-no-sops-steps = {
      expr = stepNames "plain";
      expected = [ "text" ];
    };

    test-factory-orders-steps = {
      expr = stepNames "ordered";
      expected = [
        "age-key"
        "sops"
        "copy"
        "text"
      ];
    };

    test-sharing-user-runs-in-machine-specification = {
      expr = stepNames "inherited";
      expected = [
        "text"
        "working-directory"
        "text"
        "working-directory"
        "age-key"
        "sops"
        "copy"
      ];
    };

    test-user-without-sops-has-own-specification = {
      expr = {
        machine = stepNames "unshared";
        user = stepNames "unshared-alice";
      };
      expected = {
        machine = [
          "text"
          "age-key"
          "sops"
          "copy"
        ];
        user = [ "text" ];
      };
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

    test-invocation-is-sandboxed-by-default = {
      expr = invocationWith { };
      expected = "cryl path --envsubst --binds $out --env out";
    };

    test-invocation-adds-sandbox-args-after-the-output-binds = {
      expr = invocationWith {
        sandboxArgs = [
          "--ro-binds"
          "/some path"
        ];
      };
      expected = "cryl path --envsubst --binds $out --env out --ro-binds '/some path'";
    };

    test-invocation-adds-extra-args-last = {
      expr = invocationWith {
        sandboxArgs = [ "--allow-net" ];
        extraArgs = [ "--log=debug" ];
      };
      expected = "cryl path --envsubst --binds $out --env out --allow-net '--log=debug'";
    };

    test-invocation-without-sandbox-ignores-sandbox-args = {
      expr = invocationWith {
        sandboxed = false;
        sandboxArgs = [ "--allow-net" ];
        extraArgs = [ "--log=debug" ];
      };
      expected = "cryl path --envsubst --nosandbox '--log=debug'";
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
            "cryl-ordered"
            "cryl-plain"
            "cryl-separate-alice"
            "cryl-unshared"
            "cryl-unshared-alice"
          ];
        };
      };
    };
}
