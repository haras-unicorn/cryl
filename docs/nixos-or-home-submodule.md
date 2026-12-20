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

## machineSteps

Steps in the working directory of the machine, which is named after it, by key,
ordered like `runSteps`\. A key that more than one user of the machine gives
runs once too\. The steps of the users of the machine come after these when they
have the same priority, so a step that reads their files, like one that makes a
SOPS file they share, needs `lib.mkAfter`\.

_Type:_ attribute set of list of cryl steps

_Default:_

```nix
{ }
```

## runSteps

Steps at the root of the run the machine is in, by key, for what the machines of
the run share, like a certificate authority\. A key runs once in a run, so the
machines and users that give a key have to give it the same steps\. A key holds
a list of steps, ordered by `lib.mkBefore`, `lib.mkAfter` or `lib.mkOrder`
together with all the steps of the run\.

_Type:_ attribute set of list of cryl steps

_Default:_

```nix
{ }
```

## sops\.enable

Whether the steps make an encrypted SOPS file, under the name in `sops.public`
in the working directory of the configuration, which the run copies to
`sops.path` for sops-nix\. Without it, a home configuration never shares the
SOPS file of its NixOS configuration\.

_Type:_ boolean

_Default:_

```nix
true
```

## sops\.age\.keyFile

Where sops-nix finds the private age key on the machine\. It sets
`sops.age.keyFile` and nothing else, so cryl does not put the key there\. In
tests, the test module points sops-nix to the key it puts on the node instead\.

_Type:_ null or string

_Default:_

```nix
null
```

_Example:_

```nix
"/var/lib/sops/age.txt"
```

## sops\.age\.private

Only in tests: name of the private age key that the steps make, in the working
directory of the configuration\. The test puts it on the node for sops-nix\. A
home configuration that shares the SOPS file of its NixOS configuration uses the
key of that one\. In a flake, where the private key goes is up to the steps\.

_Type:_ string

_Default:_

```nix
"age-private"
```

## sops\.path

Where the run copies the encrypted SOPS file to, and where sops-nix reads it
from: relative to the root of the flake for flakes, and to the root of the SOPS
package for tests\. A home configuration with the path of its NixOS
configuration shares its SOPS file\.

_Type:_ string

_Default:_ `sops/<host name>.yaml` for a NixOS configuration\. For a home
configuration, the one of its NixOS configuration when that has cryl and SOPS
enabled, or else `sops/<host name>-<user name>.yaml`\.

## sops\.public

Name of the encrypted SOPS file that the steps make, in the working directory of
the configuration

_Type:_ string

_Default:_

```nix
"sops-public"
```

## userSteps

Only for home configurations: steps in the working directory of the user, which
is named after it inside the one of its machine, by key, ordered like `runSteps`

_Type:_ attribute set of list of cryl steps

_Default:_

```nix
{ }
```
