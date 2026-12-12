{ selfLib, ... }:

{
  self.nixosTests.nixos = {
    flake = true;

    value =
      { lib, ... }:
      let
        text = "Hello from cryl!";
        textShellArg = lib.escapeShellArg text;
        name = "cryl-test-text";
        path = "/etc/test/${name}";
        pathShellArg = lib.escapeShellArg path;
      in
      {
        imports = [ selfLib.cryl.submodules.test ];

        cryl.enable = true;

        containers.machine = {
          sops.secrets.${name} = {
            inherit path;
          };

          cryl.enable = true;

          cryl.specification = {
            generations = [
              {
                generator = "text";
                arguments = {
                  inherit text name;
                };
              }
            ];
          };
        };

        testScript = ''
          start_all()

          machine.succeed("""[ -f ${pathShellArg} ]""")
          machine.succeed("""[ "$(cat ${pathShellArg})" = ${textShellArg} ]""")
        '';
      };
  };
}
