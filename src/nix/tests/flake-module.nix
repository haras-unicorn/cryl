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

  withSopsSteps = {
    cryl.enable = true;
    cryl.sops.age.keyFile = "/var/lib/sops/age.txt";
    cryl.machineSteps = {
      text = steps;
      sops = lib.mkAfter (selfLib.cryl.tests.sopsSteps { secret = "secret"; });
    };
  };

  withUser =
    {
      config,
      crylEnabledInOs,
    }:
    {
      users.groups.alice = { };
      users.users.alice = {
        isNormalUser = true;
        group = "alice";
      };

      home-manager.users.alice = {
        imports = [
          inputs.sops-nix.homeManagerModules.sops
          config.flake.homeModules.cryl
        ];

        home.stateVersion = "26.11";
        cryl.enable = true;
        cryl.sops.age.keyFile = "/home/alice/age.txt";
        cryl.userSteps.text = steps;
      };

      cryl.enable = crylEnabledInOs;
      cryl.machineSteps.text = steps;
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

          cryl.specifications.other.steps.text = steps;

          flake.nixosConfigurations.exported = makeMachine {
            inherit config;
            hostName = "exported";
            modules = [ withSopsSteps ];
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

  homeConfig =
    machine:
    downstream.nixosConfigurations.${machine}.config.home-manager.users.alice;

  homeCrylConfig = machine: (homeConfig machine).cryl;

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

    test-cryl-output-has-a-run-per-specification = {
      expr = builtins.attrNames downstream.cryl.rendered;
      expected = [
        "default"
        "other"
      ];
    };

    test-the-default-run-copies-the-sops-files-and-no-age-key-in-a-flake = {
      expr = (lib.last downstream.cryl.rendered.default.steps).listing.value;
      expected = {
        "sops/exported.yaml" = "exported/sops-public";
        "sops/inherited.yaml" = "inherited/sops-public";
        "sops/separate-alice.yaml" = "separate/alice/sops-public";
      };
    };

    test-a-machine-reads-its-sops-file-from-the-flake = {
      expr = lib.hasSuffix "/sops/exported.yaml" downstream.nixosConfigurations.exported.config.sops.defaultSopsFile;
      expected = true;
    };

    test-the-age-key-file-of-cryl-sets-the-one-of-sops = {
      expr = downstream.nixosConfigurations.exported.config.sops.age.keyFile;
      expected = "/var/lib/sops/age.txt";
    };

    test-the-age-key-file-of-cryl-sets-the-one-of-sops-for-home = {
      expr = (homeConfig "separate").sops.age.keyFile;
      expected = "/home/alice/age.txt";
    };

    test-home-inherits-sops-path-from-enabled-nixos = {
      expr = (homeCrylConfig "inherited").sops.path;
      expected = "sops/inherited.yaml";
    };

    test-home-has-own-sops-path-without-nixos = {
      expr = (homeCrylConfig "separate").sops.path;
      expected = "sops/separate-alice.yaml";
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
        test-the-package-of-a-run-builds = {
          expr = builtins.isString downstream.packages.${system}.cryl-default.drvPath;
          expected = true;
        };

        test-package-per-run = {
          expr = builtins.attrNames (
            lib.filterAttrs (
              name: _: lib.hasPrefix "cryl-" name
            ) downstream.packages.${system}
          );
          expected = [
            "cryl-default"
            "cryl-other"
          ];
        };
      };
    };
}
