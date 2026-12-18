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
        shared = "$out/shared";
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

        cryl.specifications.default.steps = lib.mkBefore [
          {
            step = "text";
            inherit text;
            name = "${shared}/${name}";
          }
        ];

        containers = lib.listToAttrs (
          builtins.map (machine: {
            name = machine;
            value = {
              sops.secrets.${name} = {
                inherit path;
              };

              cryl.enable = true;

              cryl.steps = [
                {
                  step = "copy";
                  direction = "import";
                  path = shared;
                  listing = {
                    type = "list";
                    value = [ name ];
                  };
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
            ${machine}.succeed("""[ "$(cat ${pathShellArg})" = ${textShellArg} ]""")
          '') machines
        ));
      };
  };
}
