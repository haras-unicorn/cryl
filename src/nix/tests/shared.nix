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
        sharedName = "$out/shared/${name}";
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

        cryl.specifications.default = {
          generations = lib.mkBefore [
            {
              generator = "text";
              arguments = {
                inherit text;
                name = sharedName;
              };
            }
          ];
        };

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
                    generator = "copy";
                    arguments = {
                      from = sharedName;
                      to = name;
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
            ${machine}.succeed("""[ "$(cat ${pathShellArg})" = ${textShellArg} ]""")
          '') machines
        ));
      };
  };
}
