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

        containers = lib.listToAttrs (
          builtins.map (machine: {
            name = machine;
            value = {
              sops.secrets.${name} = {
                inherit path;
              };

              cryl.enable = true;

              cryl.specification = {
                generations = [
                  {
                    generator = "text";
                    arguments = {
                      inherit name;
                      text = makeText machine;
                    };
                  }
                ];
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
            ${machine}.succeed("""[ "$(cat ${pathShellArg})" = ${makeTextShellArg machine} ]""")
          '') machines
        ));
      };
  };
}
