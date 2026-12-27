# MCP D-Bus Server

A Model Context Protocol (MCP) server that enables AI assistants to interact
with D-Bus services on Linux systems. This server provides a bridge between MCP
clients (like Claude Desktop or Visual Studio Code) and the D-Bus inter-process
communication system.

D-Bus is a message bus system used for inter-process communication on Linux
systems. This MCP server allows AI assistants to call methods on D-Bus services,
enabling interaction with desktop applications, session services, system
services, and other D-Bus-enabled software.

## Features

- **D-Bus Method Calls**: Execute methods on any accessible D-Bus service
- **Type Inference**: Pass arguments as JSON values; the server discovers the
  method's input signature through introspection and encodes them. Supports
  basic types, arrays, dictionaries, structs, nested containers, and variants
  (Unix file descriptors are not supported by JSON/MCP).
- **Explicit Signature Fallback**: Supply the D-Bus input signature when
  introspection is unavailable or restricted.
- **Batching**: Call the same method sequentially with multiple argument lists.
- **Service Discovery**: List D-Bus services currently available on the selected
  bus, with an optional regular expression filter.
- **Session/System Bus Access**: Connects to D-Bus and enables IPC usage
- **JSON Response Format**: Returns D-Bus method results as JSON for easy consumption

## Installation

### Prerequisites

- Rust (latest stable version)
- Linux system with D-Bus
- Access to the D-Bus you intend to use (session and/or system)

### Building from Source

1. Clone the repository:
   ```bash
   git clone https://github.com/Familex/mcp_dbus.git
   cd mcp_dbus
   ```

2. Build the project:
   ```bash
   cargo build --release
   ```

3. The binary will be available at `target/release/mcp_dbus`

### Installing with Cargo

```bash
cargo install --git https://github.com/Familex/mcp_dbus.git
```

## Configuration

### Bus Selection

By default, `bus` is a required tool argument and every call must choose
`"session"` or `"system"`. To lock a server to one bus, pass `--session` or
`--system` in the `args` array; the flags are mutually exclusive and the `bus`
argument is omitted from the tool schema when locked. For example,
`"args": ["--session"]`.

### Claude Desktop

Add the following to your Claude Desktop configuration file:

**macOS**: `~/Library/Application Support/Claude/claude_desktop_config.json`
**Linux**: `~/.config/claude/claude_desktop_config.json`
**Windows**: `%APPDATA%\Claude\claude_desktop_config.json`

```json
{
  "mcpServers": {
    "dbus_system": {
      "command": "/path/to/mcp_dbus",
      "args": ["--system"]
    },
    "dbus_session": {
      "command": "/path/to/mcp_dbus",
      "args": ["--session"]
    }
  }
}
```

Replace `/path/to/mcp_dbus` with the actual path to your compiled binary.

### VS Code with MCP Extension

If using VS Code with an MCP extension, add the server configuration to your
settings:

```json
{
  "mcp.servers": {
    "dbus_system": {
      "command": "/path/to/mcp_dbus",
      "args": ["--system"]
    },
    "dbus_session": {
      "command": "/path/to/mcp_dbus",
      "args": ["--session"]
    }
  }
}
```

## Usage

The server provides four tools.

### `list_dbus_services`

Lists currently available D-Bus services on the selected bus.

**Parameters:**
- `bus`: Bus to use: `"session"` or `"system"`. Required unless the server is
  locked to a bus; omitted from the schema on locked servers
- `filter`: Optional regular expression in Rust regex syntax, matched against
  service names (for example `^org\.gnome\.`)

Example result (with `filter` set to `^org\.gnome\.`):

```json
{
  "bus": "session",
  "services": [
    "org.gnome.keyring"
  ]
}
```

### `list_dbus_methods`

Lists the methods available on an object, including argument names and input/output
signatures, so the raw introspection XML does not need to be parsed by hand.

**Parameters:**
- `service`: The D-Bus service name
- `object_path`: The D-Bus object path
- `bus`: Bus to use: `"session"` or `"system"`. Required unless the server is
  locked to a bus; omitted from the schema on locked servers
- `interface`: Optional interface name to limit the result to one interface

Example result (filtered to `org.gtk.Actions`):

```json
{
  "service": "org.gnome.dspy",
  "object_path": "/org/gnome/dspy",
  "interfaces": [
    {
      "name": "org.gtk.Actions",
      "methods": [
        {"name": "List", "input_signature": "", "inputs": [], "output_signature": "as", "outputs": [{"name": "list", "type": "as"}]},
        {"name": "Describe", "input_signature": "s", "inputs": [{"name": "action_name", "type": "s"}], "output_signature": "(bgav)", "outputs": [{"name": "description", "type": "(bgav)"}]},
        {"name": "DescribeAll", "input_signature": "", "inputs": [], "output_signature": "a{s(bgav)}", "outputs": [{"name": "descriptions", "type": "a{s(bgav)}"}]},
        {"name": "Activate", "input_signature": "sava{sv}", "inputs": [{"name": "action_name", "type": "s"}, {"name": "parameter", "type": "av"}, {"name": "platform_data", "type": "a{sv}"}], "output_signature": "", "outputs": []},
        {"name": "SetState", "input_signature": "sva{sv}", "inputs": [{"name": "action_name", "type": "s"}, {"name": "value", "type": "v"}, {"name": "platform_data", "type": "a{sv}"}], "output_signature": "", "outputs": []}
      ]
    }
  ]
}
```

### `call_dbus_method`

Calls one method on a D-Bus service.

**Parameters:**
- `service`: The D-Bus service name (e.g., `"org.freedesktop.systemd1"`)
- `object_path`: The D-Bus object path (e.g., `"/org/freedesktop/systemd1"`)
- `interface`: The D-Bus interface name (e.g., `"org.freedesktop.systemd1.Manager"`)
- `method`: The method name to call (e.g., `"ListUnits"`)
- `bus`: Bus to use: `"session"` or `"system"`. Required unless the server is
  locked to a bus; omitted from the schema on locked servers
- `signature`: Optional D-Bus input signature for the method, e.g. `"ss"`,
  `"a{sv}"`, or `"(su)"`. When omitted, the server introspects the object to
  discover it. Use `""` for a method with no arguments
- `args`: Array of JSON argument values; types are inferred from the method
  signature (see [Argument Inference](#argument-inference))

### `call_dbus_method_batch`

Calls the same method sequentially with different argument lists.

**Parameters:**
- `service`, `object_path`, `interface`, `method`, `bus`, `signature`: Same as
  `call_dbus_method`; the signature is discovered once for the whole batch
- `calls`: Array of argument lists (up to 100 calls per batch). Each entry is
  one invocation and uses the same JSON and type-inference rules as `args`; a
  call with no arguments is `[]`
- `on_error`: `"stop"` (default) stops at the first failed call; `"continue"`
  runs every call and reports each result

The batch returns a JSON object like:

```json
{
  "results": [
    { "index": 0, "status": "ok", "value": [] },
    { "index": 1, "status": "error", "error": "..." }
  ],
  "stopped_early": true
}
```

Each `value` has the same shape as the single-call result. `stopped_early` is
true when `on_error` is `"stop"` and calls after the failing one were not run.

### Argument Inference

Arguments are JSON values. The server discovers the method's input signature
from the object's introspection data (or uses the optional `signature` field)
and converts each value to the expected D-Bus type.

| D-Bus signature | JSON value |
|---|---|
| `s` | string |
| `y`, `n`, `q`, `i`, `u`, `x`, `t` | integer (or decimal string) within range |
| `b` | boolean (or `true`/`false`/`yes`/`no`/`on`/`off`/`1`/`0` string) |
| `d` | number (or decimal string) |
| `o`, `g` | string, validated as an object path / signature |
| `aT` | array of values matching `T` |
| `a{KT}` | object mapping keys to values, or array of `[key, value]` pairs |
| `(T...)` | array of values in field order |
| `v` | typed wrapper `{"$<signature>": value}` |

Empty arrays (`[]`) and empty dictionaries (`{}`) are supported. JSON `null` is
not a D-Bus value and is rejected. Unix file descriptors (`h`) cannot be sent
through JSON tool arguments.

A variant (`v`) does not imply its inner type, so it must use a typed wrapper
whose key is `$` plus a D-Bus signature:

```json
{ "$s": "hello" }
{ "$u": 42 }
{ "$as": ["a", "b"] }
{ "$a{sv}": { "urgency": { "$y": 1 } } }
```

The same wrappers are used for values inside an `a{sv}` dictionary. For
example, a method taking `a{sv}` can receive:

```json
{ "urgency": { "$y": 1 } }
```

If introspection is unavailable or restricted, pass the method's D-Bus input
signature in the `signature` field to skip the introspection call. The error
messages include the expected D-Bus type and argument position.

### Example Usage

#### List SystemD Units

```json
{
  "service": "org.freedesktop.systemd1",
  "object_path": "/org/freedesktop/systemd1",
  "interface": "org.freedesktop.systemd1.Manager",
  "method": "ListUnits",
  "bus": "system",
  "args": []
}
```

#### Get System Hostname

```json
{
  "service": "org.freedesktop.hostname1",
  "object_path": "/org/freedesktop/hostname1",
  "interface": "org.freedesktop.DBus.Properties",
  "method": "Get",
  "bus": "system",
  "args": ["org.freedesktop.hostname1", "Hostname"]
}
```

#### Send Desktop Notification

```json
{
  "service": "org.freedesktop.Notifications",
  "object_path": "/org/freedesktop/Notifications",
  "interface": "org.freedesktop.Notifications",
  "method": "Notify",
  "bus": "session",
  "args": [
    "mcp-dbus",
    0,
    "",
    "Test Notification",
    "This is a test message from MCP D-Bus",
    [],
    { "urgency": { "$y": 1 } },
    5000
  ]
}
```

#### Batch: Look Up Several Names

```json
{
  "service": "org.freedesktop.DBus",
  "object_path": "/org/freedesktop/DBus",
  "interface": "org.freedesktop.DBus",
  "method": "GetNameOwner",
  "bus": "session",
  "calls": [
    ["org.freedesktop.DBus"],
    ["org.freedesktop.Notifications"]
  ],
  "on_error": "continue"
}
```

## Common D-Bus Services

Here are some commonly available D-Bus services you can interact with:

- **systemd**: `org.freedesktop.systemd1` - System and service management
- **NetworkManager**: `org.freedesktop.NetworkManager` - Network configuration
- **UPower**: `org.freedesktop.UPower` - Power management information
- **Notifications**: `org.freedesktop.Notifications` - Desktop notifications
- **Login1**: `org.freedesktop.login1` - Login and session management
- **Hostname1**: `org.freedesktop.hostname1` - System hostname information

Use tools like [D-Spy](https://flathub.org/en/apps/org.gnome.dspy) or `busctl`
to explore available services and their methods.

System services such as systemd and NetworkManager live on the system bus;
desktop services such as Notifications live on the session bus.

## Troubleshooting

### Permission Issues

If you encounter permission errors:

1. Ensure your user has access to the system/session D-Bus
2. Some operations may require elevated privileges
3. Check D-Bus service policies in `/etc/dbus-1/system.d/`

### Common Errors

- **"Failed to connect to D-Bus"**: D-Bus daemon not running or permission issues
- **"Could not introspect object"**: introspection is unavailable or restricted;
  pass the method's D-Bus input signature in the `signature` field
- **"D-Bus call ... failed"**: the service returned an error for the method call
- **"Argument count mismatch"**: the number of JSON arguments does not match the
  method's input signature
- **"expected D-Bus type ..."**: a JSON value does not match the inferred type;
  the message includes the argument index and expected type
- **"expected a typed variant wrapper"**: a variant (`v`) or `a{sv}` value needs
  an explicit wrapper such as `{"$s": "hello"}` or `{"$u": 42}`

## Development

### Running Tests

```bash
cargo test
```

### Building Documentation

```bash
cargo doc --open
```

## License

This project is licensed under the MIT License. See the [LICENSE](./LICENSE) file
for details.

## Contributing

Contributions are welcome! Please feel free to submit issues, feature requests,
or pull requests.

## Acknowledgements

- Original repo: https://github.com/subpop/mcp_dbus
