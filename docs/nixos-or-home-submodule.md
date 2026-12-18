## enable

Whether to enable cryl\.

_Type:_ boolean

_Default:_

```nix
false
```

_Example:_

```nix
true
```

## sops\.enable

Whether the steps make an encrypted SOPS file and an age key, and the
specification exports them\. Without it, a home configuration never shares the
SOPS file of its nixos configuration\.

The steps are the user’s: they make the age key and the SOPS file in the working
directory of the configuration, under the names in `sops.public` and
`sops.age.private`\.

_Type:_ boolean

_Default:_

```nix
true
```

## sops\.age\.export

Whether to export the private SOPS age file

_Type:_ boolean

_Default:_ `true` for tests and `false` for flakes

## sops\.age\.path

Age private key location relative to the root of the output\. For tests relative
to the root of the generated SOPS package and for flakes relative to the flake
root\. Make sure to add this path to gitignore\.

_Type:_ string

## sops\.age\.private

Name of the private age key that the steps make, in the working directory of the
configuration

_Type:_ string

_Default:_

```nix
"age-private"
```

## sops\.path

Encrypted SOPS file location relative to the root of the output\. For tests
relative to the root of the generated SOPS package and for flakes relative to
the flake root\.

_Type:_ string

## sops\.public

Name of the encrypted SOPS file that the steps make, in the working directory of
the configuration

_Type:_ string

_Default:_

```nix
"sops-public"
```

## steps

Cryl steps for this nixos configuration or home configuration, run in order\.
Each step is an attrset with the name of the step in `step` and its arguments
next to it\.

_Type:_ list of raw value

_Default:_

```nix
[ ]
```
