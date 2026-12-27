use anyhow::Error;
use directories::{ProjectDirs, UserDirs};
use mcp_dbus::{Bus, handler::DBusHandler};
use rust_mcp_sdk::{
    McpServer, ServerDetails, StdioTransport, ToMcpServerHandler, TransportOptions,
    mcp_server::{McpServerOptions, server_runtime},
    schema::{Implementation, ServerCapabilities, ServerCapabilitiesTools},
};
use std::fs::create_dir_all;
use tracing_subscriber::{self, EnvFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};

fn parse_bus_flag<I>(args: I) -> Result<Option<Bus>, Error>
where
    I: IntoIterator<Item = String>,
{
    let mut selected = None;
    for arg in args {
        let bus = match arg.as_str() {
            "--session" => Bus::Session,
            "--system" => Bus::System,
            other => {
                return Err(Error::msg(format!(
                    "Unsupported argument '{}': expected --session or --system",
                    other
                )));
            }
        };
        if selected.is_some() {
            return Err(Error::msg(
                "Only one of --session or --system may be specified",
            ));
        }
        selected = Some(bus);
    }
    Ok(selected)
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    let bus = parse_bus_flag(std::env::args().skip(1))?;

    // Set up logging directory
    let project_dirs = ProjectDirs::from("net", "sub-pop", "mcp_dbus")
        .ok_or_else(|| Error::msg("Failed to determine project directories"))?;
    let log_file_path = match project_dirs.state_dir() {
        Some(state_dir) => state_dir.join("tool_calls.jsonl"),
        None => {
            // Fall back to manually determined user directories.
            let user_dirs = UserDirs::new().expect("Failed to determine user directories");
            user_dirs
                .home_dir()
                .join("local")
                .join("state")
                .join("mcp_dbus")
                .join("tool_calls.jsonl")
        }
    };
    let log_parent = log_file_path.parent().unwrap();
    create_dir_all(log_parent)
        .map_err(|e| Error::msg(format!("Failed to create log directory: {}", e)))?;

    // Initialize tracing with file and stderr logging.
    let file_appender = tracing_appender::rolling::daily(log_parent, "tool_calls.jsonl");
    let (non_blocking, _guard) = tracing_appender::non_blocking(file_appender);

    tracing_subscriber::registry()
        .with(EnvFilter::from_default_env().add_directive(tracing::Level::DEBUG.into()))
        .with(
            fmt::layer()
                .with_writer(std::io::stderr)
                .json()
                .with_ansi(false),
        )
        .with(
            fmt::layer()
                .with_writer(non_blocking)
                .json()
                .with_ansi(false),
        )
        .init();

    tracing::info!("starting");

    let bus_instructions = match bus {
        Some(Bus::Session) => "This server is locked to the session D-Bus.",
        Some(Bus::System) => "This server is locked to the system D-Bus.",
        None => {
            "This server is unlocked: every call must include the `bus` argument set to \
             `session` or `system`."
        }
    };
    let instructions = format!(
        "Use list_dbus_services to discover available service names, optionally with a regex \
         filter. Use list_dbus_methods to discover the methods and input/output signatures \
         available on an object. Use call_dbus_method to call one D-Bus method and \
         call_dbus_method_batch to call the same method sequentially with different argument \
         lists. Arguments are JSON values whose \
         D-Bus types are inferred from the method's input signature automatically discovered through \
         introspection. If introspection is unavailable or restricted, pass the method's D-Bus \
         input signature in the `signature` field (for example \"ss\", \"a{{sv}}\", or \"(su)\"). \
         Variant (type `v`) values must be wrapped as a single-key object such as \
         {{\"$s\": \"hello\"}} or {{\"$u\": 42}}. For batches, `calls` is an array of argument \
         arrays and `on_error` defaults to \"stop\" (or use \"continue\"). {bus_instructions} \
         Tool errors describe the expected type and how to fix the arguments."
    );

    // Define server details & capabilities
    let server_details = ServerDetails {
        server_info: Implementation {
            name: env!("CARGO_PKG_NAME").to_string(),
            title: Some("D-Bus Method invocation".to_string()),
            version: env!("CARGO_PKG_VERSION").to_string(),
            description: Some(env!("CARGO_PKG_DESCRIPTION").to_string()),
            icons: vec![],
            website_url: None,
        },
        capabilities: ServerCapabilities {
            tools: Some(ServerCapabilitiesTools { list_changed: None }),
            ..Default::default()
        },
        instructions: Some(instructions),
        meta: None,
    };

    // Create transport with default options
    let transport = StdioTransport::new(TransportOptions::default())
        .map_err(|e| Error::msg(format!("{}", e)))?;

    // Create custom handler
    let handler = DBusHandler::new(bus).to_mcp_server_handler();

    // Create Server
    let server = server_runtime::create_server(McpServerOptions {
        server_details,
        transport,
        handler,
        message_observer: None,
    });

    // Start!
    server
        .start()
        .await
        .map_err(|e| Error::msg(format!("{}", e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Option<Bus>, Error> {
        parse_bus_flag(args.iter().map(|arg| arg.to_string()))
    }

    #[test]
    fn test_no_bus_flag() {
        assert_eq!(parse(&[]).unwrap(), None);
    }

    #[test]
    fn test_session_bus_flag() {
        assert_eq!(parse(&["--session"]).unwrap(), Some(Bus::Session));
    }

    #[test]
    fn test_system_bus_flag() {
        assert_eq!(parse(&["--system"]).unwrap(), Some(Bus::System));
    }

    #[test]
    fn test_bus_flags_are_mutually_exclusive() {
        assert!(parse(&["--session", "--system"]).is_err());
        assert!(parse(&["--session", "--session"]).is_err());
    }

    #[test]
    fn test_unknown_bus_flag_is_rejected() {
        assert!(parse(&["--bogus"]).is_err());
    }
}
