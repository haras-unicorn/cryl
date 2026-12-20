{ selfLib, ... }:

{
  self.nixosTests.shared = {
    flake = true;

    value =
      { lib, ... }:
      let
        text = "Hello from cryl!";
        textShellArg = lib.escapeShellArg text;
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

        containers = lib.listToAttrs (
          builtins.map (machine: {
            name = machine;
            value = {
              sops.secrets.${name} = {
                inherit path;
              };

              cryl.enable = true;

              cryl.runSteps.shared = [
                {
                  step = "text";
                  inherit text name;
                }
              ];

              cryl.machineSteps.secrets = selfLib.cryl.tests.sopsSteps {
                ${name} = "../${name}";
              };
            };
          }) machines
        );

        testScript = ''
          start_all()
        ''
        + (builtins.concatStringsSep "\n" (
          builtins.map (machine: ''
            ${machine}.succeed("""[ -f ${pathShellArg} ]""")
            ${machine}.succeed("""[ "$(cat ${pathShellArg})" = ${textShellArg} ]""")
          '') machines
        ));
      };
  };
}
