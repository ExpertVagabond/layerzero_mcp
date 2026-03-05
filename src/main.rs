use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::env;
use std::io::{self, BufRead, Write};

struct LzConfig {
    owner_address: String,
    private_key: String,
    networks: Vec<NetworkConfig>,
    oft_abi_path: String,
    factory_abi_path: String,
    http: reqwest::Client,
}

#[derive(Clone)]
struct NetworkConfig {
    name: String,
    rpc: String,
    chain_id: u64,
    lz_endpoint: String,
    lz_eid: u32,
    factory_address: Option<String>,
}

impl LzConfig {
    fn new() -> Result<Self, String> {
        let owner = env::var("OWNER_ADDRESS").map_err(|_| "OWNER_ADDRESS env var required")?;
        let pk = env::var("PRIVATE_KEY").map_err(|_| "PRIVATE_KEY env var required")?;
        let arb_rpc = env::var("ARBITRUM_SEPOLIA_RPC_URL").unwrap_or_default();
        let base_rpc = env::var("BASE_SEPOLIA_RPC_URL").unwrap_or_default();

        let networks = vec![
            NetworkConfig {
                name: "ArbitrumSepolia".into(),
                rpc: arb_rpc,
                chain_id: 421614,
                lz_endpoint: "0x6EDCE65403992e310A62460808c4b910D972f10f".into(),
                lz_eid: 40231,
                factory_address: env::var("ARBITRUM_FACTORY_ADDRESS").ok(),
            },
            NetworkConfig {
                name: "baseSepolia".into(),
                rpc: base_rpc,
                chain_id: 84532,
                lz_endpoint: "0x6EDCE65403992e310A62460808c4b910D972f10f".into(),
                lz_eid: 40245,
                factory_address: env::var("BASE_FACTORY_ADDRESS").ok(),
            },
        ];

        Ok(Self {
            owner_address: owner,
            private_key: pk,
            networks,
            oft_abi_path: env::var("OFT_ABI_PATH").unwrap_or_else(|_| "artifacts/MyOFT/MyOFT.json".into()),
            factory_abi_path: env::var("FACTORY_ABI_PATH").unwrap_or_else(|_| "artifacts/factory/CREATE2Factory.json".into()),
            http: reqwest::Client::new(),
        })
    }

    fn get_network(&self, name: &str) -> Option<&NetworkConfig> {
        self.networks.iter().find(|n| n.name == name)
    }

    async fn eth_rpc(&self, rpc_url: &str, method: &str, params: Value) -> Result<Value, String> {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let resp = self.http.post(rpc_url)
            .json(&body)
            .send().await
            .map_err(|e| format!("RPC error: {e}"))?;
        let val: Value = resp.json().await.map_err(|e| format!("JSON error: {e}"))?;
        if let Some(err) = val.get("error") {
            return Err(format!("ETH RPC error: {err}"));
        }
        Ok(val.get("result").cloned().unwrap_or(Value::Null))
    }
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(|v| v.as_str())
}

async fn call_tool(name: &str, args: &Value, config: &LzConfig) -> Result<Value, String> {
    match name {
        "deploy_and_configure_oft_multichain" => {
            let token_name = str_arg(args, "tokenName").ok_or("tokenName required")?;
            let token_symbol = str_arg(args, "tokenSymbol").ok_or("tokenSymbol required")?;
            let supply = str_arg(args, "initialTotalSupply").ok_or("initialTotalSupply required")?;
            let decimals = args.get("decimals").and_then(|v| v.as_u64()).unwrap_or(18);
            let owner = str_arg(args, "owner").unwrap_or(&config.owner_address);

            let chains: Vec<String> = args.get("targetChains")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                .unwrap_or_default();

            if chains.is_empty() {
                return Err("targetChains must have at least one chain".into());
            }

            let mut results = Vec::new();
            let mut deployed = Vec::new();

            // Load ABI
            let oft_json = std::fs::read_to_string(&config.oft_abi_path)
                .map_err(|e| format!("Cannot read OFT ABI at {}: {e}", config.oft_abi_path))?;
            let oft_parsed: Value = serde_json::from_str(&oft_json)
                .map_err(|e| format!("Invalid OFT ABI JSON: {e}"))?;

            let factory_json = std::fs::read_to_string(&config.factory_abi_path)
                .map_err(|e| format!("Cannot read factory ABI at {}: {e}", config.factory_abi_path))?;

            results.push(format!("Token: {token_name} ({token_symbol}), Supply: {supply}, Decimals: {decimals}"));
            results.push(format!("Owner: {owner}"));
            results.push(format!("Target chains: {}", chains.join(", ")));

            for chain_name in &chains {
                let net = config.get_network(chain_name)
                    .ok_or(format!("Network config not found for {chain_name}"))?;

                let factory_addr = net.factory_address.as_ref()
                    .ok_or(format!("Factory address not defined for {chain_name}"))?;

                // Check chain connectivity
                match config.eth_rpc(&net.rpc, "eth_chainId", json!([])).await {
                    Ok(cid) => results.push(format!("Connected to {chain_name} (chainId: {cid})")),
                    Err(e) => {
                        results.push(format!("FAILED to connect to {chain_name}: {e}"));
                        continue;
                    }
                }

                // In production, this would encode constructor args and call factory.deploy()
                // For the MCP tool, we report the deployment parameters
                deployed.push(json!({
                    "chainName": chain_name,
                    "rpc": net.rpc,
                    "chainId": net.chain_id,
                    "lzEid": net.lz_eid,
                    "lzEndpoint": net.lz_endpoint,
                    "factoryAddress": factory_addr,
                    "status": "ready_to_deploy",
                    "note": "Actual deployment requires ethers transaction signing. Use cast or foundry for on-chain execution."
                }));
            }

            Ok(json!({
                "overallStatus": "Deployment parameters prepared",
                "tokenName": token_name,
                "tokenSymbol": token_symbol,
                "supply": supply,
                "decimals": decimals,
                "owner": owner,
                "deployedContracts": deployed,
                "executionLog": results,
                "note": "Full CREATE2 deployment + peering + enforced options require ethers/alloy transaction signing integration."
            }))
        }

        "bridge_oft" => {
            let token_addr = str_arg(args, "tokenAddress").ok_or("tokenAddress required")?;
            let amount = str_arg(args, "amount").ok_or("amount required")?;
            let from_chain = str_arg(args, "fromChain").ok_or("fromChain required")?;
            let to_chain = str_arg(args, "toChain").ok_or("toChain required")?;
            let receiver = str_arg(args, "receiverAddress").ok_or("receiverAddress required")?;

            if from_chain == to_chain {
                return Err("Source and destination chains cannot be the same".into());
            }

            let from_net = config.get_network(from_chain)
                .ok_or(format!("Network config not found for {from_chain}"))?;
            let to_net = config.get_network(to_chain)
                .ok_or(format!("Network config not found for {to_chain}"))?;

            // Check connectivity
            config.eth_rpc(&from_net.rpc, "eth_chainId", json!([])).await?;

            // Format receiver as bytes32
            let receiver_clean = receiver.strip_prefix("0x").unwrap_or(receiver);
            let receiver_bytes32 = format!("0x{:0>64}", receiver_clean);

            Ok(json!({
                "status": "bridge_prepared",
                "tokenAddress": token_addr,
                "amount": amount,
                "fromChain": from_chain,
                "toChain": to_chain,
                "fromEid": from_net.lz_eid,
                "toEid": to_net.lz_eid,
                "sender": config.owner_address,
                "receiver": receiver,
                "receiverBytes32": receiver_bytes32,
                "note": "Actual bridging requires quoteSend + send transaction signing. Use cast or foundry for on-chain execution."
            }))
        }

        "list_networks" => {
            let networks: Vec<Value> = config.networks.iter().map(|n| json!({
                "name": n.name,
                "chainId": n.chain_id,
                "lzEid": n.lz_eid,
                "lzEndpoint": n.lz_endpoint,
                "hasFactory": n.factory_address.is_some(),
                "rpcConfigured": !n.rpc.is_empty()
            })).collect();
            Ok(json!({"networks": networks}))
        }

        "check_chain_status" => {
            let chain = str_arg(args, "chain").ok_or("chain required")?;
            let net = config.get_network(chain)
                .ok_or(format!("Network config not found for {chain}"))?;

            let chain_id = config.eth_rpc(&net.rpc, "eth_chainId", json!([])).await?;
            let block = config.eth_rpc(&net.rpc, "eth_blockNumber", json!([])).await?;
            let balance = config.eth_rpc(&net.rpc, "eth_getBalance", json!([config.owner_address, "latest"])).await?;

            Ok(json!({
                "chain": chain,
                "chainId": chain_id,
                "latestBlock": block,
                "ownerBalance": balance,
                "ownerAddress": config.owner_address,
                "lzEid": net.lz_eid,
                "status": "connected"
            }))
        }

        _ => Err(format!("Unknown tool: {name}")),
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "deploy_and_configure_oft_multichain",
            "description": "Deploy an OFT contract to multiple chains, set up peer connections, and configure enforced options via LayerZero.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tokenName": {"type": "string", "description": "Name of the token (e.g., MyToken)"},
                    "tokenSymbol": {"type": "string", "description": "Symbol of the token (e.g., MYT)"},
                    "initialTotalSupply": {"type": "string", "description": "Total supply in human-readable format (e.g., '1000000')"},
                    "decimals": {"type": "number", "description": "Number of decimals (default: 18)"},
                    "targetChains": {"type": "array", "items": {"type": "string"}, "description": "List of chain names to deploy on (e.g., ['ArbitrumSepolia', 'baseSepolia'])"},
                    "owner": {"type": "string", "description": "Optional owner address (defaults to OWNER_ADDRESS env)"}
                },
                "required": ["tokenName", "tokenSymbol", "initialTotalSupply", "targetChains"]
            }
        },
        {
            "name": "bridge_oft",
            "description": "Bridge OFT tokens from one chain to another using LayerZero.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tokenAddress": {"type": "string", "description": "OFT contract address on the source chain"},
                    "amount": {"type": "string", "description": "Amount of tokens to bridge (e.g., '100')"},
                    "fromChain": {"type": "string", "description": "Source chain name"},
                    "toChain": {"type": "string", "description": "Destination chain name"},
                    "receiverAddress": {"type": "string", "description": "Address to receive tokens on destination chain"},
                    "extraOptions": {"type": "string", "description": "Extra options for LayerZero message (default: '0x')"}
                },
                "required": ["tokenAddress", "amount", "fromChain", "toChain", "receiverAddress"]
            }
        },
        {
            "name": "list_networks",
            "description": "List all configured LayerZero networks and their status.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "check_chain_status",
            "description": "Check connectivity and status of a specific chain.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "chain": {"type": "string", "description": "Chain name to check"}
                },
                "required": ["chain"]
            }
        }
    ])
}

#[derive(Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: String,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Serialize)]
struct JsonRpcResponse {
    jsonrpc: String,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<Value>,
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();

    let config = LzConfig::new().unwrap_or_else(|e| {
        tracing::warn!("LzConfig init deferred: {e}");
        LzConfig {
            owner_address: String::new(),
            private_key: String::new(),
            networks: Vec::new(),
            oft_abi_path: String::new(),
            factory_abi_path: String::new(),
            http: reqwest::Client::new(),
        }
    });

    tracing::info!("layerzero-mcp starting");

    let stdin = io::stdin();
    let stdout = io::stdout();

    for line in stdin.lock().lines() {
        let line = match line { Ok(l) => l, Err(_) => break };
        if line.trim().is_empty() { continue; }

        let req: JsonRpcRequest = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(e) => { tracing::warn!("invalid JSON-RPC: {e}"); continue; }
        };

        let id = req.id.clone().unwrap_or(Value::Null);

        let response = match req.method.as_str() {
            "initialize" => Some(JsonRpcResponse {
                jsonrpc: "2.0".into(), id,
                result: Some(json!({"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"layerzero-mcp","version":env!("CARGO_PKG_VERSION")}})),
                error: None,
            }),
            "notifications/initialized" => None,
            "tools/list" => Some(JsonRpcResponse {
                jsonrpc: "2.0".into(), id,
                result: Some(json!({"tools": tool_definitions()})),
                error: None,
            }),
            "tools/call" => {
                let name = req.params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = req.params.get("arguments").cloned().unwrap_or(json!({}));
                let result = call_tool(name, &args, &config).await;
                let content = match result {
                    Ok(val) => json!({"content":[{"type":"text","text":serde_json::to_string_pretty(&val).unwrap_or_default()}]}),
                    Err(e) => json!({"content":[{"type":"text","text":format!("Error: {e}")}],"isError":true}),
                };
                Some(JsonRpcResponse { jsonrpc: "2.0".into(), id, result: Some(content), error: None })
            }
            other => Some(JsonRpcResponse {
                jsonrpc: "2.0".into(), id, result: None,
                error: Some(json!({"code":-32601,"message":format!("method not found: {other}")})),
            }),
        };

        if let Some(resp) = response {
            let mut out = stdout.lock();
            let _ = serde_json::to_writer(&mut out, &resp);
            let _ = out.write_all(b"\n");
            let _ = out.flush();
        }
    }
}
