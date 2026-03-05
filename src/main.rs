use serde::Deserialize;
use serde_json::{json, Value};
use std::io::BufRead;
use std::process::Command;

#[derive(Deserialize)]
struct JsonRpcRequest { #[allow(dead_code)] jsonrpc: String, id: Option<Value>, method: String, params: Option<Value> }

fn run_node(script: &str) -> Result<String, String> {
    let output = Command::new("node").args(["-e", script]).output()
        .map_err(|e| format!("node failed: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    if output.status.success() { Ok(stdout) } else { Err(format!("{stdout}\n{stderr}")) }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "deploy_and_configure_oft_multichain",
            "description": "Deploy OFT contract to multiple chains, set up peer connections, and configure enforced options via LayerZero",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tokenName": {"type":"string","description":"Token name (e.g. MyToken)"},
                    "tokenSymbol": {"type":"string","description":"Token symbol (e.g. MYT)"},
                    "initialTotalSupply": {"type":"string","description":"Total supply in human-readable format"},
                    "decimals": {"type":"integer","description":"Token decimals (default 18)","default":18},
                    "targetChains": {"type":"array","items":{"type":"string"},"description":"Chain names to deploy on"},
                    "owner": {"type":"string","description":"Optional owner address"}
                },
                "required": ["tokenName","tokenSymbol","initialTotalSupply","targetChains"]
            }
        },
        {
            "name": "bridge_oft",
            "description": "Bridge OFT tokens from one chain to another using LayerZero",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tokenAddress": {"type":"string","description":"OFT contract address on source chain"},
                    "amount": {"type":"string","description":"Amount to bridge"},
                    "fromChain": {"type":"string","description":"Source chain name"},
                    "toChain": {"type":"string","description":"Destination chain name"},
                    "receiverAddress": {"type":"string","description":"Receiver address on destination"},
                    "extraOptions": {"type":"string","description":"Extra LayerZero options","default":"0x"}
                },
                "required": ["tokenAddress","amount","fromChain","toChain","receiverAddress"]
            }
        }
    ])
}

fn call_tool(name: &str, args: &Value) -> Value {
    let text = match name {
        "deploy_and_configure_oft_multichain" | "bridge_oft" => {
            // These operations require ethers.js and contract ABIs — delegate to the TypeScript implementation
            format!("LayerZero {} operation requires ethers.js runtime.\nArgs: {}\n\nRun the original TypeScript server for blockchain operations.", name, serde_json::to_string_pretty(args).unwrap_or_default())
        }
        _ => format!("Unknown tool: {name}"),
    };
    json!({"content":[{"type":"text","text":text}]})
}

fn main() {
    tracing_subscriber::fmt().with_env_filter("info").with_writer(std::io::stderr).init();
    eprintln!("[layerzero-mcp] Starting with 2 tools");
    let stdin = std::io::stdin();
    let mut line = String::new();
    loop {
        line.clear();
        if stdin.lock().read_line(&mut line).unwrap_or(0) == 0 { break; }
        let trimmed = line.trim();
        if trimmed.is_empty() { continue; }
        let req: JsonRpcRequest = match serde_json::from_str(trimmed) { Ok(r) => r, Err(_) => continue };
        let resp = match req.method.as_str() {
            "initialize" => json!({"jsonrpc":"2.0","id":req.id,"result":{"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"layerzero-oft-mcp","version":"0.1.0"}}}),
            "notifications/initialized" => continue,
            "tools/list" => json!({"jsonrpc":"2.0","id":req.id,"result":{"tools":tool_definitions()}}),
            "tools/call" => {
                let params = req.params.unwrap_or(json!({}));
                let name = params["name"].as_str().unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                json!({"jsonrpc":"2.0","id":req.id,"result":call_tool(name, &args)})
            }
            _ => json!({"jsonrpc":"2.0","id":req.id,"error":{"code":-32601,"message":"Method not found"}}),
        };
        println!("{}", serde_json::to_string(&resp).unwrap());
    }
}
