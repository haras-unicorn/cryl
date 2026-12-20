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

## extraArgs

Extra cryl arguments, passed whether it runs sandboxed or not\. They are escaped
for the shell, so `$out` stays as it is\.

_Type:_ list of string

_Default:_

```nix
[ ]
```

## sandboxArgs

Extra cryl arguments, passed only when it runs sandboxed, for example
`--ro-binds` or `--tools`\. They come after the arguments that bind `$out`, and
are escaped for the shell like `extraArgs`\.

_Type:_ list of string

_Default:_

```nix
[ ]
```

## sandboxed

Whether to run cryl sandboxed

_Type:_ boolean

_Default:_ `true` for flakes, `false` for tests

## specifications

Cryl runs by name\. Each one is one specification: its own steps and the steps
of its machines and their users, ordered together and each in its working
directory, and at the end a `copy` step that copies the SOPS files of its
machines out\. `default` is always there\.

_Type:_ attribute set of (submodule)

_Default:_

```nix
{ }
```

## specifications\.\<name>\.machines

Machines in the run, by name\. Each one runs its steps in a working directory
named after it, and the run copies its SOPS file out at the end\. A machine is
in one run at most\. Unless it is set, `default` has every machine with cryl
that no other run lists\.

_Type:_ list of string

_Default:_

```nix
[ ]
```

## specifications\.\<name>\.state

State file of the steps that make secrets and do not have their own `state`: a
path relative to the directory the run starts in, or an attrset with the `path`
and the `format` of the file\. Nothing keeps it from one run to the next here,
so every run makes all the secrets, unless the steps import and export it\.

_Type:_ string or attribute set of string

_Default:_

```nix
"cryl-state.toml"
```

## specifications\.\<name>\.steps

Steps of the run itself, at the root of its working directory, by key\. A key
holds a list of steps, and each step is an attrset with the name of the step in
`step` and its arguments next to it\. The run orders them together with the
steps of its machines and their users, by their `lib.mkBefore`, `lib.mkAfter` or
`lib.mkOrder`\.

_Type:_ attribute set of list of cryl steps

_Default:_

```nix
{ }
```
