{
  inputs,
  lib,
  selfLib,
  ...
}:

let
  orderedSteps = lib.mkOptionType {
    name = "crylOrderedSteps";
    description = "list of cryl steps";
    descriptionClass = "noun";
    check = value: builtins.isList value && builtins.all builtins.isAttrs value;
    # NOTE: the module system takes `mkOrder` off a definition before a type
    # merges it and leaves its priority on the definition, which is how the
    # list types order their definitions; this type keeps every definition
    # apart with its priority instead, so that a run orders the steps of all
    # of its machines together
    merge =
      _: definitions:
      builtins.map (definition: {
        priority = definition.priority or lib.modules.defaultOrderPriority;
        steps = definition.value;
      }) definitions;
    emptyValue.value = [ ];
  };

  stepsOption =
    description:
    lib.mkOption {
      type = selfLib.cryl.types.steps;
      default = { };
      inherit description;
    };
in
{
  self.lib.cryl.types.steps = lib.types.attrsOf orderedSteps;

  self.lib.cryl.submodules.specification =
    { lib, ... }:
    {
      options = {
        state = lib.mkOption {
          type = lib.types.either lib.types.str (lib.types.attrsOf lib.types.str);
          default = "cryl-state.toml";
          description = ''
            State file of the steps that make secrets and do not have their own
            `state`: a path relative to the directory the run starts in, or an
            attrset with the `path` and the `format` of the file. Nothing
            keeps it from one run to the next here, so every run makes all the
            secrets, unless the steps import and export it.
          '';
        };

        steps = stepsOption ''
          Steps of the run itself, at the root of its working directory, by
          key. A key holds a list of steps, and each step is an attrset with
          the name of the step in `step` and its arguments next to it. The run
          orders them together with the steps of its machines and their users,
          by their `lib.mkBefore`, `lib.mkAfter` or `lib.mkOrder`.
        '';

        machines = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          description = ''
            Machines in the run, by name. Each one runs its steps in a working
            directory named after it, and the run copies its SOPS file out at
            the end. A machine is in one run at most. Unless it is set,
            `default` has every machine with cryl that no other run lists.
          '';
        };
      };
    };

  self.lib.cryl.submodules.nixosOrHome =
    { lib, config, ... }:
    {
      options = {
        enable = lib.mkEnableOption "cryl";

        runSteps = stepsOption ''
          Steps at the root of the run the machine is in, by key, for what the
          machines of the run share, like a certificate authority. A key runs
          once in a run, so the machines and users that give a key have to give
          it the same steps. A key holds a list of steps, ordered by
          `lib.mkBefore`, `lib.mkAfter` or `lib.mkOrder` together with all the
          steps of the run.
        '';

        machineSteps = stepsOption ''
          Steps in the working directory of the machine, which is named after
          it, by key, ordered like `runSteps`. A key that more than one user of
          the machine gives runs once too. The steps of the users of the
          machine come after these when they have the same priority, so a step
          that reads their files, like one that makes a SOPS file they share,
          needs `lib.mkAfter`.
        '';

        sops = {
          enable = lib.mkOption {
            type = lib.types.bool;
            default = true;
            description = ''
              Whether the steps make an encrypted SOPS file, under the name in
              `sops.public` in the working directory of the configuration,
              which the run copies to `sops.path` for sops-nix. Without it, a
              home configuration never shares the SOPS file of its NixOS
              configuration.
            '';
          };

          public = lib.mkOption {
            type = lib.types.str;
            default = "sops-public";
            description = ''
              Name of the encrypted SOPS file that the steps make, in the
              working directory of the configuration
            '';
          };

          path = lib.mkOption {
            type = lib.types.str;
            defaultText = lib.literalMD ''
              `sops/<host name>.yaml` for a NixOS configuration. For a home
              configuration, the one of its NixOS configuration when that has
              cryl and SOPS enabled, or else `sops/<host name>-<user name>.yaml`.
            '';
            description = ''
              Where the run copies the encrypted SOPS file to, and where
              sops-nix reads it from: relative to the root of the flake for
              flakes, and to the root of the SOPS package for tests. A home
              configuration with the path of its NixOS configuration shares its
              SOPS file.
            '';
          };

          age.keyFile = lib.mkOption {
            type = lib.types.nullOr lib.types.str;
            default = null;
            example = "/var/lib/sops/age.txt";
            description = ''
              Where sops-nix finds the private age key on the machine. It sets
              `sops.age.keyFile` and nothing else, so cryl does not put the
              key there. In tests, the test module points sops-nix to the key
              it puts on the node instead.
            '';
          };
        };

        exports = lib.mkOption {
          type = lib.types.attrsOf lib.types.str;
          default = { };
          internal = true;
          description = ''
            Files of the working directory of the configuration that the run
            copies out at its end, by where they go
          '';
        };
      };

      config.exports = lib.optionalAttrs config.sops.enable {
        ${config.sops.path} = config.sops.public;
      };
    };

  self.lib.cryl.submodules.home = {
    imports = [ selfLib.cryl.submodules.nixosOrHome ];

    options.userSteps = stepsOption ''
      Only for home configurations: steps in the working directory of the
      user, which is named after it inside the one of its machine, by key,
      ordered like `runSteps`
    '';
  };

  self.lib.cryl.submodules.testAge = {
    options.sops.age.private = lib.mkOption {
      type = lib.types.str;
      default = "age-private";
      description = ''
        Only in tests: name of the private age key that the steps make, in the
        working directory of the configuration. The test puts it on the node
        for sops-nix. A home configuration that shares the SOPS file of its
        NixOS configuration uses the key of that one. In a flake, where the
        private key goes is up to the steps.
      '';
    };
  };

  self.lib.cryl.submodules.flakeOrTest =
    { lib, config, ... }:
    let
      machineCrylsOf =
        machine: lib.optional (machine ? cryl && machine.cryl.enable) machine.cryl;

      userCrylsOf =
        machine:
        lib.mapAttrsToList
          (name: user: {
            inherit name;
            inherit (user) cryl;
          })
          (
            lib.filterAttrs (_: user: user ? cryl && user.cryl.enable) (
              machine.home-manager.users or { }
            )
          );

      crylMachines = lib.filterAttrs (
        _: machine: machineCrylsOf machine != [ ] || userCrylsOf machine != [ ]
      ) config.nixosConfigurations;

      machinesOf =
        specifications:
        builtins.concatMap (specification: specification.machines) (
          builtins.attrValues specifications
        );

      leftoverMachines =
        let
          listedElsewhere = machinesOf (
            builtins.removeAttrs config.specifications [ "default" ]
          );
        in
        builtins.filter (name: !(builtins.elem name listedElsewhere)) (
          builtins.attrNames crylMachines
        );

      machineOf =
        runName: machineName:
        if !(config.nixosConfigurations ? ${machineName}) then
          builtins.throw "The cryl run `${runName}` lists `${machineName}`, which is no machine of this flake or test"
        else if
          lib.count (name: name == machineName) (machinesOf config.specifications) > 1
        then
          builtins.throw "The machine `${machineName}` is in more than one cryl run, but only one run can make its SOPS file"
        else
          config.nixosConfigurations.${machineName};

      membersOf =
        runName: specification:
        builtins.map (
          name:
          let
            machine = machineOf runName name;
          in
          {
            inherit name;
            cryls = machineCrylsOf machine;
            users = userCrylsOf machine;
          }
        ) (builtins.sort builtins.lessThan specification.machines);

      sourcesOf =
        specification: members:
        let
          sourcesOfMember =
            member:
            builtins.map (cryl: {
              folder = [ ];
              steps = cryl.runSteps;
            }) member.cryls
            ++ builtins.map (user: {
              folder = [ ];
              steps = user.cryl.runSteps;
            }) member.users
            ++ builtins.map (cryl: {
              folder = [ member.name ];
              steps = cryl.machineSteps;
            }) member.cryls
            ++ builtins.map (user: {
              folder = [ member.name ];
              steps = user.cryl.machineSteps;
            }) member.users
            ++ builtins.map (user: {
              folder = [
                member.name
                user.name
              ];
              steps = user.cryl.userSteps;
            }) member.users;
        in
        [
          {
            folder = [ ];
            inherit (specification) steps;
          }
        ]
        ++ builtins.concatMap sourcesOfMember members;

      groupsOf =
        sources:
        builtins.concatMap (
          source:
          lib.mapAttrsToList (key: definitions: {
            inherit (source) folder;
            inherit key definitions;
          }) source.steps
        ) sources;

      folderName =
        folder:
        if folder == [ ] then "the root" else "`${lib.concatStringsSep "/" folder}`";

      withoutDuplicates =
        runName: groups:
        let
          keep =
            kept: group:
            let
              identity = builtins.toJSON [
                group.folder
                group.key
              ];
            in
            if !(kept.definitions ? ${identity}) then
              {
                definitions = kept.definitions // {
                  ${identity} = group.definitions;
                };
                groups = kept.groups ++ [ group ];
              }
            else if kept.definitions.${identity} == group.definitions then
              kept
            else
              builtins.throw "In the cryl run `${runName}`, machines or users give the key `${group.key}` in ${folderName group.folder} different steps";
        in
        (builtins.foldl' keep {
          definitions = { };
          groups = [ ];
        } groups).groups;

      inOrder =
        groups:
        builtins.sort (left: right: left.priority < right.priority) (
          builtins.concatMap (
            group:
            builtins.map (definition: {
              inherit (group) folder;
              inherit (definition) priority steps;
            }) group.definitions
          ) groups
        );

      sharedLength =
        from: to:
        if from != [ ] && to != [ ] && builtins.head from == builtins.head to then
          1 + sharedLength (builtins.tail from) (builtins.tail to)
        else
          0;

      move =
        from: to:
        let
          shared = sharedLength from to;
          up = builtins.genList (_: "..") (builtins.length from - shared);
          down = lib.drop shared to;
        in
        lib.optional (from != to) {
          step = "working-directory";
          path = lib.concatStringsSep "/" (up ++ down);
        };

      inFolders =
        items:
        let
          walked =
            builtins.foldl'
              (done: item: {
                inherit (item) folder;
                steps = done.steps ++ move done.folder item.folder ++ item.steps;
              })
              {
                folder = [ ];
                steps = [ ];
              }
              (builtins.filter (item: item.steps != [ ]) items);
        in
        walked.steps ++ move walked.folder [ ];

      exportsOf =
        runName: members:
        let
          inFolder =
            folder: exports:
            builtins.mapAttrs (
              _: file: lib.concatStringsSep "/" (folder ++ [ file ])
            ) exports;

          addTo =
            exports: more:
            builtins.foldl' (
              all: destination:
              if all ? ${destination} then
                builtins.throw "In the cryl run `${runName}`, more than one machine or user copies a file to `${destination}`"
              else
                all // { ${destination} = more.${destination}; }
            ) exports (builtins.attrNames more);

          exportsOfMember =
            member:
            let
              machineExports = builtins.foldl' (
                all: cryl: addTo all (inFolder [ member.name ] cryl.exports)
              ) { } member.cryls;

              userExports =
                user:
                builtins.removeAttrs (inFolder [
                  member.name
                  user.name
                ] user.cryl.exports) (builtins.attrNames machineExports);
            in
            builtins.foldl' (
              all: user: addTo all (userExports user)
            ) machineExports member.users;
        in
        builtins.foldl' (all: member: addTo all (exportsOfMember member)) { } members;

      exportSteps =
        exports:
        lib.optional (exports != { }) {
          step = "copy";
          direction = "export";
          path = "$out";
          listing = {
            type = "map";
            value = exports;
          };
        };

      render =
        runName: specification:
        let
          members = membersOf runName specification;
          groups = withoutDuplicates runName (groupsOf (sourcesOf specification members));
        in
        {
          inherit (specification) state;
          steps = inFolders (inOrder groups) ++ exportSteps (exportsOf runName members);
        };
    in
    {
      options = {
        enable = lib.mkEnableOption "cryl";

        specifications = lib.mkOption {
          type = lib.types.attrsOf (
            lib.types.submodule selfLib.cryl.submodules.specification
          );
          default = { };
          description = ''
            Cryl runs by name. Each one is one specification: its own steps and
            the steps of its machines and their users, ordered together and each
            in its working directory, and at the end a `copy` step that copies
            the SOPS files of its machines out. `default` is always there.
          '';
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
          description = ''
            Extra cryl arguments, passed whether it runs sandboxed or not. They
            are escaped for the shell, so `$out` stays as it is.
          '';
        };

        sandboxArgs = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          description = ''
            Extra cryl arguments, passed only when it runs sandboxed, for
            example `--ro-binds` or `--tools`. They come after the arguments
            that bind `$out`, and are escaped for the shell like `extraArgs`.
          '';
        };

        rendered = lib.mkOption {
          type = lib.types.attrsOf lib.types.raw;
          readOnly = true;
          internal = true;
          description = ''
            The specifications as cryl gets them, with all of their steps in
            order and `working-directory` steps between their working
            directories
          '';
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
            sandboxArgs =
              if config.sandboxed then
                [
                  "--binds"
                  "$out"
                  "--env"
                  "out"
                ]
                ++ builtins.map lib.escapeShellArg config.sandboxArgs
              else
                [ "--nosandbox" ];
            extraArgs = builtins.map lib.escapeShellArg config.extraArgs;
          in
          lib.concatStringsSep " " (
            [
              "cryl"
              "path"
              "--envsubst"
            ]
            ++ sandboxArgs
            ++ extraArgs
          )
        );

        specifications = lib.mkIf config.enable {
          default.machines = lib.mkDefault leftoverMachines;
        };

        rendered = builtins.mapAttrs render config.specifications;
      };
    };

  self.lib.cryl.submodules.test =
    let
      stateVersion = "26.11";
    in
    {
      imports = [ selfLib.cryl.modules.test ];

      node.pkgsReadOnly = false;

      nodeDefaults.virtualisation.graphics = false;

      defaults = {
        imports = [
          inputs.home-manager.nixosModules.default
          inputs.sops-nix.nixosModules.sops
        ];

        system.stateVersion = stateVersion;

        home-manager.sharedModules = [
          inputs.sops-nix.homeManagerModules.sops
          {
            home.stateVersion = stateVersion;
          }
        ];
      };
    };

  # NOTE: the steps the tests use to make an age key and a SOPS file of the
  # given secrets, a map of SOPS keys to files, under the default names
  self.lib.cryl.tests.sopsSteps =
    secrets:
    let
      placeholders = lib.mapAttrs (_: file: "<<cryl:file:${file}>>") secrets;
    in
    [
      {
        step = "age-key";
        private = "age-private";
        public = "age-public";
      }
      {
        step = "yaml";
        name = "sops-private";
        value = placeholders;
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

  self.unitTests.lib =
    let
      textStep = name: {
        step = "text";
        inherit name;
        text = name;
      };

      crylOf =
        submodule: module:
        (lib.evalModules {
          modules = [
            submodule
            {
              enable = true;
              sops.enable = lib.mkDefault false;
              sops.path = lib.mkDefault "sops/default.yaml";
            }
            module
          ];
        }).config;

      machine = module: { cryl = crylOf selfLib.cryl.submodules.nixosOrHome module; };

      user = module: { cryl = crylOf selfLib.cryl.submodules.home module; };

      renderedWith =
        {
          machines,
          specifications ? { },
        }:
        (lib.evalModules {
          modules = [
            selfLib.cryl.submodules.flakeOrTest
            {
              enable = true;
              defaultSandboxed = true;
              nixosConfigurations = machines;
              inherit specifications;
            }
          ];
        }).config.rendered;

      shown = builtins.map (
        step: if step.step == "working-directory" then "cd ${step.path}" else step.name
      );

      shownRun = name: arguments: shown (renderedWith arguments).${name}.steps;

      forced = value: builtins.deepSeq value value;
    in
    {
      test-the-steps-type-keeps-definitions-apart-with-their-priority = {
        expr =
          (lib.evalModules {
            modules = [
              { options.steps = lib.mkOption { type = selfLib.cryl.types.steps; }; }
              { steps.a = lib.mkAfter [ (textStep "late") ]; }
              { steps.a = [ (textStep "middle") ]; }
              { steps.a = lib.mkBefore [ (textStep "early") ]; }
              { steps.b = lib.mkIf false [ (textStep "never") ]; }
            ];
          }).config.steps;
        expected = {
          a = [
            {
              priority = 500;
              steps = [ (textStep "early") ];
            }
            {
              priority = 1000;
              steps = [ (textStep "middle") ];
            }
            {
              priority = 1500;
              steps = [ (textStep "late") ];
            }
          ];
        };
      };

      test-a-run-orders-the-steps-of-all-its-machines-by-priority = {
        expr = shownRun "default" {
          machines = {
            a = machine {
              machineSteps.late = lib.mkAfter [ (textStep "a-late") ];
              machineSteps.own = [ (textStep "a") ];
            };
            b = machine { machineSteps.own = [ (textStep "b") ]; };
          };
          specifications.default.steps = {
            first = lib.mkBefore [ (textStep "first") ];
            last = lib.mkAfter [ (textStep "last") ];
          };
        };
        expected = [
          "first"
          "cd a"
          "a"
          "cd ../b"
          "b"
          "cd .."
          "last"
          "cd a"
          "a-late"
          "cd .."
        ];
      };

      test-a-key-that-machines-share-runs-once = {
        expr = shownRun "default" {
          machines = {
            a = machine {
              runSteps.ca = [ (textStep "ca") ];
              machineSteps.own = [ (textStep "a") ];
            };
            b = machine {
              runSteps.ca = [ (textStep "ca") ];
              machineSteps.own = [ (textStep "b") ];
            };
          };
        };
        expected = [
          "ca"
          "cd a"
          "a"
          "cd ../b"
          "b"
          "cd .."
        ];
      };

      test-a-key-that-machines-give-different-steps-fails = {
        expr = forced (renderedWith {
          machines = {
            a = machine { runSteps.ca = [ (textStep "ca") ]; };
            b = machine { runSteps.ca = [ (textStep "other") ]; };
          };
        });
        expectedError.type = "ThrownError";
      };

      test-users-run-in-a-working-directory-inside-their-machine = {
        expr = shownRun "default" {
          machines.m =
            machine {
              runSteps.run = [ (textStep "m-run") ];
              machineSteps.own = [ (textStep "m") ];
            }
            // {
              home-manager.users.alice = user {
                runSteps.alice-run = [ (textStep "alice-run") ];
                machineSteps.alice-machine = [ (textStep "alice-machine") ];
                userSteps.alice = [ (textStep "alice") ];
              };
            };
        };
        expected = [
          "m-run"
          "alice-run"
          "cd m"
          "m"
          "alice-machine"
          "cd alice"
          "alice"
          "cd ../.."
        ];
      };

      test-default-has-the-machines-no-other-run-lists = {
        expr =
          let
            rendered = renderedWith {
              machines = {
                a = machine { machineSteps.own = [ (textStep "a") ]; };
                b = machine { machineSteps.own = [ (textStep "b") ]; };
                c = machine { machineSteps.own = [ (textStep "c") ]; };
                without-cryl = { };
              };
              specifications.other.machines = [ "b" ];
            };
          in
          {
            default = shown rendered.default.steps;
            other = shown rendered.other.steps;
          };
        expected = {
          default = [
            "cd a"
            "a"
            "cd ../c"
            "c"
            "cd .."
          ];
          other = [
            "cd b"
            "b"
            "cd .."
          ];
        };
      };

      test-a-machine-can-be-in-no-run = {
        expr = shownRun "default" {
          machines = {
            a = machine { machineSteps.own = [ (textStep "a") ]; };
            b = machine { machineSteps.own = [ (textStep "b") ]; };
          };
          specifications.default.machines = [ "a" ];
        };
        expected = [
          "cd a"
          "a"
          "cd .."
        ];
      };

      test-a-machine-in-two-runs-fails = {
        expr = forced (renderedWith {
          machines.a = machine { };
          specifications = {
            default.machines = [ "a" ];
            other.machines = [ "a" ];
          };
        });
        expectedError.type = "ThrownError";
      };

      test-a-run-with-an-unknown-machine-fails = {
        expr = forced (renderedWith {
          machines = { };
          specifications.other.machines = [ "nope" ];
        });
        expectedError.type = "ThrownError";
      };

      test-the-run-copies-the-sops-files-out-at-the-end = {
        expr =
          lib.last
            (renderedWith {
              machines.m =
                machine {
                  sops.enable = true;
                  sops.path = "sops/m.yaml";
                  machineSteps.own = [ (textStep "m") ];
                }
                // {
                  home-manager.users = {
                    alice = user {
                      sops.enable = true;
                      sops.path = "sops/m.yaml";
                    };
                    bob = user {
                      sops.enable = true;
                      sops.path = "sops/bob.yaml";
                      sops.public = "bob.yaml";
                    };
                  };
                };
            }).default.steps;
        expected = {
          step = "copy";
          direction = "export";
          path = "$out";
          listing = {
            type = "map";
            value = {
              "sops/m.yaml" = "m/sops-public";
              "sops/bob.yaml" = "m/bob/bob.yaml";
            };
          };
        };
      };

      test-two-copies-to-one-place-fail = {
        expr = forced (renderedWith {
          machines = {
            a = machine {
              sops.enable = true;
              sops.path = "sops/same.yaml";
            };
            b = machine {
              sops.enable = true;
              sops.path = "sops/same.yaml";
            };
          };
        });
        expectedError.type = "ThrownError";
      };
    };
}
