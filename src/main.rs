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

    // Define server details & capabilities
    let server_details = ServerDetails {
        server_info: Implementation {
            name: env!("CARGO_PKG_NAME").to_string(),
            title: Some("D-Bus Method invocation".to_string()),
            version: env!("CARGO_PKG_VERSION").to_string(),
            description: Some(env!("CARGO_PKG_DESCRIPTION").to_string()),
            icons: vec![],
            website_url: Some(env!("CARGO_PKG_REPOSITORY").to_string()),
        },
        capabilities: ServerCapabilities {
            tools: Some(ServerCapabilitiesTools { list_changed: None }),
            ..Default::default()
        },
        instructions: Some(String::from(match bus {
            Some(Bus::Session) => {
                "Use this tool to call methods on the session D-Bus. This server is locked to the session bus. For example, invoke a method like 'GetProperty' or 'CallWithArgs' on a specified service. Ensure the service name, object path, interface, and method name are provided, and include any required arguments in the call."
            }
            Some(Bus::System) => {
                "Use this tool to call methods on the system D-Bus. This server is locked to the system bus. For example, invoke a method like 'GetProperty' or 'CallWithArgs' on a specified service. Ensure the service name, object path, interface, and method name are provided, and include any required arguments in the call."
            }
            None => {
                "Use this tool to call methods on D-Bus services. The bus argument is required and must be either 'session' or 'system'. For example, invoke a method like 'GetProperty' or 'CallWithArgs' on a specified service. Ensure the service name, object path, interface, and method name are provided, and include any required arguments in the call."
            }
        })),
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
