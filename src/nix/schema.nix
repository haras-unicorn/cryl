{ self, ... }:

{
  perSystem =
    { pkgs, system, ... }:
    {
      checks.schema =
        pkgs.runCommand "cryl-schema-check"
          {
            nativeBuildInputs = [
              self.packages.${system}.unwrapped
              pkgs.diffutils
            ];
          }
          ''
            cryl schema | diff ${self}/assets/schema.json -
            touch $out
          '';
    };
}
