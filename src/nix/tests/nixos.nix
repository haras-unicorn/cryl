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

          # NOTE: the test points sops-nix to the key it puts on the
          # node, whatever this says
          cryl.sops.age.keyFile = "/var/lib/sops/age.txt";

          cryl.machineSteps.secrets = [
            {
              step = "text";
              inherit text name;
            }
          ]
          ++ selfLib.cryl.tests.sopsSteps { ${name} = name; };
        };

        testScript = ''
          start_all()

          machine.succeed("""[ -f ${pathShellArg} ]""")
          machine.succeed("""[ "$(cat ${pathShellArg})" = ${textShellArg} ]""")
        '';
      };
  };
}
