{ self, config, ... }:

{
  self.overlays.overlays.cryl-docs = {
    flake = true;

    value =
      final: _prev:
      let
        makeOptionsDocs =
          name: module:
          (final.harasPackages.mkOptionsDocs {
            inherit name;
            modules = [
              final.lib.types.noCheckForDocsModule
              module
            ];
            transformOptions =
              opt:
              opt
              // {
                visible = opt.visible or true && (builtins.head opt.loc) != "_module";
                declarations = [ ];
              };
          }).optionsCommonMark;
      in
      {
        cryl-docs = final.harasPackages.mkMdbook {
          name = "cryl-docs";
          src = self;
        };

        cryl-docs-flake-or-test-submodule = makeOptionsDocs "flake-or-test-submodule" config.self.lib.cryl.submodules.flakeOrTest;

        cryl-docs-nixos-or-home-submodule = makeOptionsDocs "nixos-or-home-submodule" {
          imports = [
            config.self.lib.cryl.submodules.home
            config.self.lib.cryl.submodules.testAge
          ];
        };
      };
  };
}
