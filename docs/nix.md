# Nix

`cryl` Nix support comprises of a flake-parts module and a test module. These
modules are mostly interchangeable so you can use the same NixOS modules for
defining NixOS configurations and NixOS tests.

The examples below use [haraspkgs](https://github.com/haras-unicorn/haraspkgs)
to make the flake, but the flake module only needs a flake-parts flake with
`pkgs` in `perSystem`.

## Runs

For cryl, a flake or a test is a cluster of machines: its NixOS configurations,
or its nodes and containers. Cryl makes their secrets in runs. A run is one
specification, and so one state file, at the root of its working directory.

- `cryl.specifications.<name>` are the runs. Each one lists its machines in
  `machines`.
- `default` is always there. Unless you set its `machines`, it has every machine
  with cryl that no other run lists.
- A machine is in one run at most, because only one run can make its SOPS file.
  A machine can also be in no run at all.
- A run with one machine is how you make the secrets of a single machine.

Every machine and every home-manager user gets a working directory in the run:

| Steps                                     | Working directory   |
| ----------------------------------------- | ------------------- |
| `steps` of the run                        | the root            |
| `runSteps` of a machine or a user         | the root            |
| `machineSteps` of a machine or a user     | `<machine>/`        |
| `userSteps` of a user (home-manager only) | `<machine>/<user>/` |

The run puts all of these into one list and adds a `working-directory` step
wherever the working directory changes. At the end, it goes back to the root and
copies the SOPS file of every machine and user to `$out`, the root of the flake
or of the SOPS package of the test.

You can see what a run looks like with `nix eval .#cryl.rendered.<name>`.

### Keys

Each of these options is an attrset of lists of steps, by key:

```nix
{
  cryl.runSteps.cluster-secret = [
    {
      step = "key";
      name = "cluster-secret";
    }
  ];
}
```

Within one working directory a key runs once, however many machines or users
give it. So every machine that needs a shared secret can give it under the same
key, and the run makes it once at the root. They have to give it the same steps,
and the run fails to evaluate when they do not.

### Order

The steps of a run are ordered like a NixOS list option: by `lib.mkBefore`,
`lib.mkAfter` and `lib.mkOrder`, on a key or on part of it.

```nix
{
  cryl.machineSteps.sops = lib.mkAfter [
    # ...
  ];
}
```

Steps with the same priority keep this order:

1. the steps of the run itself,
2. then the machines by name, and for each machine:
   1. the `runSteps` of the machine, then of its users,
   2. the `machineSteps` of the machine, then of its users,
   3. the `userSteps` of its users.

Within one option, keys with the same priority run in the order of their names.
So a machine step that reads the files of its users, like one that makes a SOPS
file they share, needs `lib.mkAfter`.

Do not rely on the steps of another machine at the same priority. They may come
before yours today and after them once you rename a machine. When machines need
the same file, give it to all of them under one key in `runSteps`. When one
machine really needs a file that only another one makes, order it with
`lib.mkOrder` on both sides.

## SOPS and age

A machine only needs to know where its SOPS file is. `cryl.sops.path` is where
the run copies it to and where sops-nix reads it from, and the steps make it in
the working directory of the machine under the name in `cryl.sops.public`.

In a flake, cryl does nothing with the age key that decrypts it. Where the
private key goes is up to the steps: a file the flake ignores, OpenBao, or no
key at all when sops-nix uses the SSH host key of the machine. You set
`sops.age.keyFile` or `sops.age.sshKeyPaths` for sops-nix yourself.

In a test, the test module also puts the private age key on every node, from the
name in `cryl.sops.age.private` in the working directory of the node.

## Example

The following flake uses the same NixOS module to configure a NixOS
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

              cryl.machineSteps.secrets = [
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

                  # NOTE: only in the flake, where the private key is
                  # up to you; the test puts it on the node itself
                  cryl.machineSteps.age = nixpkgs.lib.mkAfter [
                    {
                      step = "copy";
                      direction = "export";
                      path = "$out/age";
                      listing = {
                        type = "map";
                        value."machine.txt" = "age-private";
                      };
                    }
                  ];
                  sops.age.keyFile = "/var/lib/sops/age.txt";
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

- `cryl.enable = true;` (inside the flake-parts module): This adds a NixOS
  module named "cryl" to your flake. It sets the default SOPS file of each NixOS
  configuration with cryl to `sops/<host name>.yaml` in the flake.

  It also adds a "cryl-\<name of run\>" package for each run, "cryl-default"
  included, that runs cryl with the specification of the run and copies the SOPS
  files into the flake. Run them inside your flake: they find its root to know
  where `$out` is.

- `sops.secrets.cryl-secret = { ...`: The secret that `sops-nix` reads from the
  SOPS file. Its name is the key the `yaml` step gives it in the plain file that
  the `sops` step encrypts, with `<<cryl:file:...>>` standing for the content of
  the file of the secret.

  How the age key and the SOPS file are made is up to the steps, so the
  recipients, the keys and the format are as many and as different as the steps
  say, see the [sops step](./steps.md#sops).

- `cryl.enable = true;` (inside the NixOS module): This tells the flake-parts
  and test modules to take this NixOS configuration or node into account. With
  no other runs, it is in `default`.

- `cryl.machineSteps.secrets = [ ...`: The steps of the machine, which run in
  its working directory, `machine/` here.

- `cryl.machineSteps.age = nixpkgs.lib.mkAfter [ ...`: Only in the flake, a step
  that copies the private age key to `age/machine.txt` in the flake. It needs
  `mkAfter` to come after `secrets`, which makes the key, because `age` comes
  first by name. Keep that folder out of git, and put the key on the machine at
  `sops.age.keyFile` yourself. It is one way to do it: the steps can also put
  the key in OpenBao, or sops-nix can use the SSH host key of the machine.

- `cryl.enable = true;` (inside the test module): Much like the flake-parts
  module, the test module makes the runs of the test, and a `cryl.sops.package`
  that runs them, each in a directory of its own. It sets up every node to read
  its SOPS file and its age key from that package.

- `nodes.machine = { ...`: The flake's NixOS module works in tests too. The only
  difference is that a test needs no "cryl" NixOS module: the test module adds
  it to every node through `defaults`, which NixOS configurations do not have.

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

              cryl.userSteps.secrets = [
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

- The steps are `cryl.userSteps`, so they run in the working directory of the
  user, `machine/haras/`. A user also has `cryl.runSteps` and
  `cryl.machineSteps`, for steps at the root of the run and in the working
  directory of its machine.

- The example puts the generated secret in the home directory of the machine
  user instead of `/etc` because that's more appropriate for user secrets.

- The NixOS configuration has no cryl here, so the user has its own SOPS file,
  `sops/machine-haras.yaml`. When the NixOS configuration has cryl and
  `cryl.sops.enable`, its users share its SOPS file by default, with the same
  `cryl.sops.path`. Then the machine makes the SOPS file, and its steps reach
  the files of a user in the working directory of the user, for example
  `<<cryl:file:haras/cryl-secret>>`. Those steps need `lib.mkAfter`, so they run
  after the steps of the user.

As stated above, more examples can be found in the nix tests directory of this
repository and more documentation can be found in the following chapters.
