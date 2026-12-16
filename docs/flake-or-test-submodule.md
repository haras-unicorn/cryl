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

Cryl specification attrset

_Type:_ attribute set of (submodule)

_Default:_

```nix
{ }
```

## specifications\.\<name>\.state

State file of the steps that make secrets and do not have their own `state`: a
path relative to the working directory of the step, or an attrset with the
`path` and the `format` of the file\. Nothing keeps it from one run to the next
here, so every run makes all the secrets, unless the steps import and export
it\.

_Type:_ string or attribute set of string

_Default:_

```nix
"cryl-state.toml"
```

## specifications\.\<name>\.steps

Steps of the specification, run in order\. Each step is an attrset with the name
of the step in `step` and its arguments next to it\.

_Type:_ list of raw value

_Default:_

```nix
[ ]
```
