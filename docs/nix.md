# Nix

`cryl` Nix support comprises of a flake-parts module and a test module. These
modules are mostly interchangeable so you can use the same NixOS modules for
defining NixOS configurations and NixOS tests.

The examples below use [haraspkgs](https://github.com/haras-unicorn/haraspkgs)
to make the flake, but the flake module only needs a flake-parts flake with
`pkgs` in `perSystem`.

For example, the following flake uses the same NixOS module to configure a NixOS
configuration and a NixOS test:

```nix
{
  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-<nixpkgs-release>";

    haraspkgs.url = "github:haras-unicorn/haraspkgs/<haraspkgs-release>";
    haraspkgs.inputs.nixpkgs.follows = "nixpkgs";

    sops-nix.url = "github:Mic92/sops-nix";
    sops-nix.inputs.nixpkgs.follows = "nixpkgs";

    cryl.url = "github:haras-unicorn/cryl";
    cryl.inputs.nixpkgs.follows = "nixpkgs";
    cryl.inputs.haraspkgs.follows = "haraspkgs";
    cryl.inputs.sops-nix.follows = "sops-nix";
  };

  outputs =
    {
      haraspkgs,
      cryl,
      sops-nix,
      nixpkgs,
      ...
    }@inputs:
    haraspkgs.lib.makeFlake {
      inherit inputs;
      modules = [
        cryl.flakeModules.cryl
        (
          { config, ... }:
          {
            cryl.enable = true;

            flake.nixosModules.default = {
              sops.secrets.cryl-secret = {
                path = "/etc/cryl-secret-path";
              };

              cryl.enable = true;

              cryl.steps = [
                {
                  step = "text";
                  text = "Hello from cryl!";
                  name = "cryl-secret";
                }
                # NOTE: the steps make the age key and the SOPS file,
                # under the names `cryl.sops.age.private` and
                # `cryl.sops.public`, in the working directory
                {
                  step = "age-key";
                  private = "age-private";
                  public = "age-public";
                }
                {
                  step = "yaml";
                  name = "sops-private";
                  value.cryl-secret = "<<cryl:file:cryl-secret>>";
                }
                {
                  step = "sops";
                  direction = "export";
                  keys = [ "age-public" ];
                  private = "sops-private";
                  private_format = "yaml";
                  public = "sops-public";
                  public_format = "yaml";
                }
              ];
            };

            flake.nixosConfigurations.machine = nixpkgs.lib.nixosSystem {
              modules = [
                sops-nix.nixosModules.sops
                config.flake.nixosModules.cryl
                config.flake.nixosModules.default
                {
                  nixpkgs.hostPlatform = "x86_64-linux";
                  system.stateVersion = "<nixpkgs-release>";
                }
              ];
            };

            perSystem =
              { pkgs, ... }:
              {
                checks.machine = pkgs.testers.runNixOSTest {
                  imports = [ cryl.testModules.default ];

                  cryl.enable = true;

                  nodes.machine = {
                    imports = [
                      sops-nix.nixosModules.sops
                      config.flake.nixosModules.default
                    ];
                  };

                  testScript = ''
                    start_all()
                    machine.succeed("""
                      [ -f /etc/cryl-secret-path ]
                    """)
                    machine.succeed("""
                      [ "$(cat /etc/cryl-secret-path)" = "Hello from cryl!" ]
                    """)
                  '';
                };
              };
          }
        )
      ];
    };
}
```

Explanation for key lines of code going from top to bottom:

- `cryl.enable = true;` (inside flake-parts module): This adds a nixos module
  named "cryl" to your flake that configures your default SOPS file path for
  each NixOS configuration at "/sops/\<name of configuration\>.yaml".

  Additionally, it also adds a "cryl-\<name of configuration\>" package for each
  of your NixOS configurations that runs cryl with the generated specification
  and exports the SOPS file at its configured file path. The AGE secret file at
  "/age/\<name of configuration\>.txt" is only exported when `sops.age.export`
  is enabled, and it is not by default for flakes.

  The package "cryl-default" is always created for your flake and it runs cryl
  with an aggregated specification of all of your NixOS configuration
  specifications. Each of them runs in its own working directory, which the
  "working-directory" step changes.

  The steps of a specification are the `cryl.steps` of the configuration, and
  after them a `copy` step that exports the SOPS file, and the age key when it
  is exported. The module does not make them: the steps of the configuration do,
  in its working directory, as in the example, under the names of
  `cryl.sops.public` and `cryl.sops.age.private`. The `cryl.sops.path` and
  `cryl.sops.age.path` options say where they go, and `cryl.sops.enable` turns
  the export off.

  Note, however, that the aforementioned packages need to be ran within your
  flake as they assume they can detect the root of your flake to put the
  generated SOPS files in their configured place.

  The aforementioned packages read a separate cryl output of your flake which
  can be inspected by running `nix eval .#cryl`.

- `sops.secrets.cryl-secret = { ...`: The secret that `sops-nix` reads from the
  SOPS file. Its name is the key the `yaml` step gives it in the plain file that
  the `sops` step encrypts, with `<<cryl:file:...>>` standing for the content of
  the file of the secret.

  How the age key and the SOPS file are made is up to the steps, so the
  recipients, the keys and the format are as many and as different as the steps
  say, see the [sops step](./steps.md#sops).

- `cryl.enable = true;` (inside NixOS module): This signals to the flake-parts
  and test modules that cryl is enabled for this nixosConfiguration or node and
  should be taken into account when generating the specifications for your flake
  or test.

- `flake.nixosConfigurations.machine = nixpkgs.lib.nixosSystem { ...`: As
  mentioned above, this NixOS configuration will be picked up by the cryl flake
  module (because it has `cryl.enable = true` in its configuration) to create a
  "cryl-machine" package and a specification which will be aggregated into the
  main default specification and used in the "cryl-default" package.

- `cryl.enable = true;` (inside test module): Much like the flake-parts module,
  the cryl test module also generates a separate cryl config with specifications
  and a `cryl.sops.package` that runs cryl with the default specification to
  automatically configure all test nodes to use SOPS files and AGE key files
  from it.

- `nodes.machine = { ...`: As stated before, the flake's NixOS module can be
  used with tests where the only difference is that there is no NixOS module
  specific to this test run like there is a NixOS module that you need to import
  for all of your NixOS configurations.

  This is because, in NixOS tests, cryl uses the defaults option to
  automatically include such a module into every test node which is not possible
  with NixOS configurations.

- `testScript = '' ...`: Finally, we can test that cryl has successfully
  generated a SOPS file which is read by sops-nix upon activation to decrypt and
  link our secret to the desired path.

More test examples can be found in the
[Nix tests directory](https://github.com/haras-unicorn/cryl/tree/main/src/nix/tests).

A detailed outline of all available options can be found in the following
chapters:

- [Flake or test options](./flake-or-test-submodule.md)
- [NixOS or home-manager options](./nixos-or-home-submodule.md)

## Home manager

Similarly, home-manager modules can use the `flake.homeModules.cryl` module that
the cryl flake module adds to your flake for home configurations, and the same
test module for tests. The flake needs the home-manager flake module for the
`flake.homeModules` option to exist.

```nix
{
  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-<nixpkgs-release>";

    haraspkgs.url = "github:haras-unicorn/haraspkgs/<haraspkgs-release>";
    haraspkgs.inputs.nixpkgs.follows = "nixpkgs";
    haraspkgs.inputs.home-manager.follows = "home-manager";

    home-manager.url = "github:nix-community/home-manager/release-<nixpkgs-release>";
    home-manager.inputs.nixpkgs.follows = "nixpkgs";

    sops-nix.url = "github:Mic92/sops-nix";
    sops-nix.inputs.nixpkgs.follows = "nixpkgs";

    cryl.url = "github:haras-unicorn/cryl";
    cryl.inputs.nixpkgs.follows = "nixpkgs";
    cryl.inputs.haraspkgs.follows = "haraspkgs";
    cryl.inputs.home-manager.follows = "home-manager";
    cryl.inputs.sops-nix.follows = "sops-nix";
  };

  outputs =
    {
      haraspkgs,
      cryl,
      home-manager,
      sops-nix,
      nixpkgs,
      ...
    }@inputs:
    haraspkgs.lib.makeFlake {
      inherit inputs;
      modules = [
        home-manager.flakeModules.home-manager
        cryl.flakeModules.cryl
        (
          { config, ... }:
          {
            cryl.enable = true;

            flake.homeModules.default = {
              sops.secrets.cryl-secret = {
                path = "/home/haras/cryl-secret-path";
              };

              cryl.enable = true;

              cryl.steps = [
                {
                  step = "text";
                  text = "Hello from cryl!";
                  name = "cryl-secret";
                }
                {
                  step = "age-key";
                  private = "age-private";
                  public = "age-public";
                }
                {
                  step = "yaml";
                  name = "sops-private";
                  value.cryl-secret = "<<cryl:file:cryl-secret>>";
                }
                {
                  step = "sops";
                  direction = "export";
                  keys = [ "age-public" ];
                  private = "sops-private";
                  private_format = "yaml";
                  public = "sops-public";
                  public_format = "yaml";
                }
              ];
            };

            flake.nixosModules.default =
              { pkgs, ... }:
              {
                # NOTE: only needed in test to login as user
                # to trigger sops-nix activation
                services.openssh.enable = true;
                environment.systemPackages = [ pkgs.sshpass ];

                users.groups.haras = { };

                users.users.haras = {
                  home = "/home/haras";
                  group = "haras";
                  isNormalUser = true;
                  initialPassword = "haras";
                };

                home-manager.users.haras = config.flake.homeModules.default;
              };

            flake.nixosConfigurations.machine = nixpkgs.lib.nixosSystem {
              modules = [
                sops-nix.nixosModules.sops
                home-manager.nixosModules.default
                config.flake.nixosModules.default
                {
                  nixpkgs.hostPlatform = "x86_64-linux";
                  system.stateVersion = "<nixpkgs-release>";

                  home-manager.sharedModules = [
                    sops-nix.homeManagerModules.sops
                    config.flake.homeModules.cryl
                    { home.stateVersion = "<nixpkgs-release>"; }
                  ];
                }
              ];
            };

            perSystem =
              { pkgs, ... }:
              {
                checks.machine = pkgs.testers.runNixOSTest {
                  imports = [ cryl.testModules.default ];

                  cryl.enable = true;

                  nodes.machine = {
                    imports = [
                      sops-nix.nixosModules.sops
                      home-manager.nixosModules.default
                      config.flake.nixosModules.default
                    ];

                    home-manager.sharedModules = [
                      sops-nix.homeManagerModules.sops
                      { home.stateVersion = "<nixpkgs-release>"; }
                    ];
                  };

                  testScript = ''
                    start_all()

                    # NOTE: starting sops-nix activation to
                    # populate our secret
                    machine.wait_for_unit("multi-user.target")
                    machine.succeed("""
                      sshpass -p haras ssh \
                        -o StrictHostKeyChecking=no \
                        haras@localhost \
                        'systemctl --user start --wait sops-nix'
                    """)

                    machine.succeed("""
                      [ -f /home/haras/cryl-secret-path ]
                    """)
                    machine.succeed("""
                      [ "$(cat /home/haras/cryl-secret-path)" \
                        = "Hello from cryl!" ]
                    """)
                  '';
                };
              };
          }
        )
      ];
    };
}
```

As you can see, the home-manager module here is almost identical to the NixOS
module in the previous example. Some differences as opposed to the NixOS setup:

- Instead of configuring NixOS the user "haras" is configured with minimal NixOS
  configuration for the example to work.

- In addition, NixOS is configured with `openssh` and `sshpass` just to show the
  test working because `sops-nix` has to actually run for the user before the
  secret can be tested. For the same reason the test machine is a VM, because
  containers do not support logging in as a user.

- Instead of using the `config.flake.nixosModules.cryl` and
  `sops-nix.nixosModules.sops` modules in NixOS the example uses
  `config.flake.homeModules.cryl` and `sops-nix.homeManagerModules.sops` in
  home-manager.

- The example puts the generated secret in the home directory of the machine
  user instead of `/etc` because that's more appropriate for user secrets.

- When cryl and `cryl.sops.enable` are enabled for both the NixOS configuration
  and its user, and they have the same `cryl.sops.path`, the user shares the
  SOPS file and the AGE key of the NixOS configuration. The steps of the user
  then run in the specification of the NixOS configuration, in a working
  directory named after the user, so the steps of the NixOS configuration reach
  the files of the user there, for example `<<cryl:file:test/secret>>`.
  Otherwise, the user gets its own specification, and with it
  "/sops/\<configuration\>-\<user\>.yaml" and
  "/age/\<configuration\>-\<user\>.txt".

As stated above, more examples can be found in the nix tests directory of this
repository and more documentation can be found in the following chapters.
