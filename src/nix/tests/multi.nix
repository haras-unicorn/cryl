{ selfLib, ... }:

{
  self.nixosTests.multi = {
    flake = true;

    value =
      { lib, ... }:
      let
        makeText = machine: "Hello ${machine} from cryl!";
        makeTextShellArg = machine: lib.escapeShellArg (makeText machine);
        name = "cryl-test-text";
        path = "/etc/test/${name}";
        pathShellArg = lib.escapeShellArg path;
        machines = [
          "machine1"
          "machine2"
          "machine3"
        ];
      in
      {
        imports = [ selfLib.cryl.submodules.test ];

        cryl.enable = true;

        cryl.specifications.other.machines = [ "machine3" ];

        containers = lib.listToAttrs (
          builtins.map (machine: {
            name = machine;
            value = {
              sops.secrets.${name} = {
                inherit path;
              };

              cryl.enable = true;

              cryl.machineSteps.secrets = [
                {
                  step = "text";
                  inherit name;
                  text = makeText machine;
                }
              ]
              ++ selfLib.cryl.tests.sopsSteps { ${name} = name; };
            };
          }) machines
        );

        testScript = ''
          start_all()
        ''
        + (builtins.concatStringsSep "\n" (
          builtins.map (machine: ''
            ${machine}.succeed("""[ -f ${pathShellArg} ]""")
            ${machine}.succeed("""[ "$(cat ${pathShellArg})" = ${makeTextShellArg machine} ]""")
          '') machines
        ));
      };
  };
}
