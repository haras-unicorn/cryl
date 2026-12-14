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

Whether to generate an age key and a SOPS file of the secrets, and export them\.
Without it, a home configuration never shares the SOPS file of its nixos
configuration\.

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

Name of the generated private age key

_Type:_ string

_Default:_

```nix
"age-private"
```

## sops\.age\.public

Name of the generated public age key

_Type:_ string

_Default:_

```nix
"age-public"
```

## sops\.factory

Makes the steps of the specification from `steps`, the steps of this
configuration, and `sops`, the steps that generate the age key and the SOPS file
and export them\. `sops` is empty when SOPS is off\. The default runs the SOPS
steps last\.

A home configuration that shares the SOPS file of its nixos configuration runs
inside the factory of the nixos configuration and not its own\.

_Type:_ function that evaluates to a(n) list of raw value

_Default:_

```nix
{ steps, sops }: steps ++ sops
```

## sops\.path

Encrypted SOPS file location relative to the root of the output\. For tests
relative to the root of the generated SOPS package and for flakes relative to
the flake root\.

_Type:_ string

## sops\.private

Name of the generated decrypted SOPS file

_Type:_ string

_Default:_

```nix
"sops-private"
```

## sops\.public

Name of the generated encrypted SOPS file

_Type:_ string

_Default:_

```nix
"sops-public"
```

## sops\.secrets

SOPS secrets listing

_Type:_ attribute-tagged union with choices: deep, flat, list, map

_Default:_

```nix
{
  deep = null;
}
```

## sops\.secrets\.deep

Deep listing type

_Type:_ literal value ‘’

_Default:_

```nix
null
```

## sops\.secrets\.flat

Flat listing type

_Type:_ literal value ‘’

_Default:_

```nix
null
```

## sops\.secrets\.list

List listing type

_Type:_ list of string

_Default:_

```nix
[ ]
```

## sops\.secrets\.map

Map listing type

_Type:_ attribute set of string

_Default:_

```nix
{ }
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
