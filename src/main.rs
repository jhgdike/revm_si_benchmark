use revm::{
    context::TxEnv,
    database,
    handler::{MainnetContext, MainnetEvm},
    primitives::{address, hex::{self, ToHexExt}, Address, Bytes, TxKind, U256},
    Context, ExecuteCommitEvm, MainBuilder, MainContext,
};

use std::fs;
use std::time::{Instant, Duration};
use std::thread::sleep;

// Function selectors
// const MINT_SELECTOR: [u8; 4] = [0x40, 0xc1, 0x0f, 0x19]; // mint(address,uint256)  origin
const MINT_SELECTOR: [u8; 4] = [0xa0, 0x71, 0x2d, 0x68]; // mint(uint256) busd
// const MINT_SELECTOR: [u8; 4] = [0xa0, 0x71, 0x2d, 0x68]; // mint(uint256)
const BALANCE_OF_SELECTOR: [u8; 4] = [0x70, 0xa0, 0x82, 0x31]; // balanceOf(address)
const TRANSFER_SELECTOR: [u8; 4] = [0xa9, 0x05, 0x9c, 0xbb]; // transfer(address,uint256)

// Addresses
const ALICE: Address = address!("1000000000000000000000000000000000000001");
// 静态常量仅保留示例地址，不再用于调用
// const PLACEHOLDER_CONTRACT: Address = address!("0x5dddfce53ee040d9eb21afbc0ae1bb4dbb0ba643");

// --------------------------- 规模配置函数 ---------------------------
/// 保守版：50 万次转账，较高总 gas 限制
fn get_500k_scale_config_conservative() -> (u64, u64, u64) {
    // (num_transfers, batch_gas_limit, block_gas_limit)
    // (50_000_000, 10_000_000_000_000, 100_000_000_000_000)
    // (5_000_000, 1_000_000_000_000, 10_000_000_000_000)
    (500_000, 100_000_000_000, 1_000_000_000_000)
    // (50_000, 10_000_000_000, 100_000_000_000)
    // (5, 10_000_000_000, 100_000_000_000)
}

type MyEvm = MainnetEvm<MainnetContext<database::InMemoryDB>>;

fn main() {
    println!("🚀 Pure REVM Benchmark - BIGA Token Batch Transfers");

    // Load BIGA contract bytecode
    // let biga_bytecode = load_bytecode("./bytecode/BIGA.bin");
    let biga_bytecode = load_bytecode("./bytecode/busd.bin");
    // let biga_bytecode = load_bytecode("./bytecode/wbnb.bin");
    // print!("{:?}", biga_bytecode.encode_hex());
    // return;

    // Initialize EVM
    let mut evm = Context::mainnet()
        .with_db(database::InMemoryDB::default())
        .build_mainnet();
    let mut alice_nonce = 0u64;
    // evm.ctx.cfg.enable_superinstruction = true;

    // Deploy BIGA contract
    println!("📦 Deploying BIGA contract...");
    let contract_addr = deploy_contract(&mut evm, &biga_bytecode, &mut alice_nonce);

    // Mint tokens to Alice
    println!("💰 Minting tokens to Alice...");
    let total_tokens = U256::from(1000000000) * U256::from(1000000000000000000u64); // 10M tokens (enough for 50k transfers)
    mint_tokens(&mut evm, contract_addr, total_tokens, &mut alice_nonce);

    sleep(Duration::from_secs(1));

    // Verify Alice's balance
    let alice_balance = get_token_balance(&mut evm, contract_addr, ALICE, &mut alice_nonce);
    println!("✅ Alice's balance: {} tokens", alice_balance / U256::from(1000000000000000000u64));

    // Perform batch transfers
    println!("🔄 Performing batch transfers...");

    // let (num_transfers, batch_gas_limit, _) = get_small_scale_config();
    // let (num_transfers, batch_gas_limit, _) = get_500k_scale_config();
    // let (num_transfers, batch_gas_limit, _) = get_medium_scale_config();
    let (num_transfers, batch_gas_limit, _) = get_500k_scale_config_conservative();
    let duration = perform_individual_transfers(&mut evm, contract_addr, num_transfers, batch_gas_limit, &mut alice_nonce);

    // Calculate performance metrics
    let transfers_per_second = num_transfers as f64 / duration.as_secs_f64();

    println!("⚡ Benchmark Results:");
    println!("   Transfers: {}", num_transfers);
    println!("   Duration: {:.2}ms", duration.as_millis());
    println!("   Transfers/sec: {:.2}", transfers_per_second);

    // Verify some recipient balances
    println!("🔍 Verifying transfers...");
    let start_recipient = U256::from_str_radix("3000000000000000000000000000000000000001", 16).unwrap();
    for i in 0..3 {
        let recipient = Address::from_slice(&(start_recipient + U256::from(i)).to_be_bytes::<32>()[12..]);
        let balance = get_token_balance(&mut evm, contract_addr, recipient, &mut alice_nonce);
        println!("   Recipient {}: {} tokens", i + 1, balance / U256::from(1000000000000000000u64));
    }

    // Verify Alice's final balance
    let alice_final_balance = get_token_balance(&mut evm, contract_addr, ALICE, &mut alice_nonce);
    println!("   Alice final balance: {} tokens", alice_final_balance / U256::from(1000000000000000000u64));

    println!("✨ Benchmark completed successfully!");
}

fn load_bytecode(path: &str) -> Bytes {
    let bytecode_str = fs::read_to_string(path)
        .expect("Failed to read bytecode file");
    let bytecode_str = bytecode_str.trim();

    if bytecode_str.starts_with("0x") {
        hex::decode(&bytecode_str[2..]).expect("Invalid hex in bytecode").into()
    } else {
        hex::decode(bytecode_str).expect("Invalid hex in bytecode").into()
    }
}

fn deploy_contract(evm: &mut MyEvm, bytecode: &Bytes, alice_nonce: &mut u64) -> Address {
    let tx = TxEnv {
        caller: ALICE,
        kind: TxKind::Create,
        data: bytecode.clone(),
        value: U256::ZERO,
        gas_limit: 50_000_000, // 足够部署
        nonce: *alice_nonce,
        ..Default::default()
    };

    let result = evm.transact_commit(tx).unwrap();
    if !result.is_success() {
        panic!("Contract deployment failed: {:?}", result);
    }
    let contract_addr = result.created_address().expect("no contract address returned");
    println!("BUSD deployed at: {:?}", contract_addr);

    *alice_nonce += 1;

    // 可选读取 owner，但部分合约会 early revert；跳过可避免无用 panic

    // 将代码写入固定地址，便于后续调用
    // 可选：如果想强行固定地址，可调用 set_code

    contract_addr
}

fn mint_tokens(evm: &mut MyEvm, contract: Address, amount: U256, alice_nonce: &mut u64) {
    // BUSD mint(uint256) mints to msg.sender (owner = ALICE)
    let mut calldata = Vec::new();
    calldata.extend_from_slice(&MINT_SELECTOR);
    calldata.extend_from_slice(&amount.to_be_bytes::<32>());

    let tx = TxEnv {
        caller: ALICE,
        kind: TxKind::Call(contract),
        data: Bytes::from(calldata),
        value: U256::ZERO,
        gas_limit: 1_000_000,
        nonce: *alice_nonce,
        ..Default::default()
    };

    let result = evm.transact_commit(tx).unwrap();
    if !result.is_success() {
        panic!("Mint failed: {:?}", result);
    }

    *alice_nonce += 1;
}

fn get_token_balance(evm: &mut MyEvm, contract: Address, account: Address, alice_nonce: &mut u64) -> U256 {
    let mut calldata = Vec::new();
    calldata.extend_from_slice(&BALANCE_OF_SELECTOR);
    calldata.extend_from_slice(&[0u8; 12]); // padding for address
    calldata.extend_from_slice(account.as_slice());

    let tx = TxEnv {
        caller: ALICE,
        kind: TxKind::Call(contract),
        data: Bytes::from(calldata),
        value: U256::ZERO,
        gas_limit: 1_000_000,
        nonce: *alice_nonce,
        ..Default::default()
    };

    let result = evm.transact_commit(tx).unwrap();
    if !result.is_success() {
        panic!("Balance query failed: {:?}", result);
    }

    *alice_nonce += 1;

    let output = result.output().unwrap();
    if output.len() >= 32 {
        U256::from_be_slice(&output[..32])
    } else {
        U256::ZERO
    }
}

fn perform_individual_transfers(
    evm: &mut MyEvm,
    contract: Address,
    num_transfers: u64,
    total_gas_limit: u64,
    alice_nonce: &mut u64,
) -> Duration {
    let start_recipient = U256::from_str_radix("3000000000000000000000000000000000000001", 16).unwrap();
    let amount_per_transfer = U256::from(1_000_000_000_000_000_000u64); // 1 token
    let gas_per_transfer = total_gas_limit / num_transfers;

    println!(
        "🔄 Starting individual transfers: {} transfers, gas per transfer {}",
        num_transfers, gas_per_transfer
    );

    let start_time = Instant::now();

    for i in 0..num_transfers {
        let recipient = Address::from_slice(&(start_recipient + U256::from(i)).to_be_bytes::<32>()[12..]);

        let mut calldata = Vec::new();
        calldata.extend_from_slice(&TRANSFER_SELECTOR);
        calldata.extend_from_slice(&[0u8; 12]);
        calldata.extend_from_slice(recipient.as_slice());
        calldata.extend_from_slice(&amount_per_transfer.to_be_bytes::<32>());

        let tx = TxEnv {
            caller: ALICE,
            kind: TxKind::Call(contract),
            data: Bytes::from(calldata),
            value: U256::ZERO,
            gas_limit: gas_per_transfer,
            nonce: *alice_nonce,
            ..Default::default()
        };

        let result = evm.transact_commit(tx).unwrap();
        if !result.is_success() {
            panic!("Transfer failed at {}: {:?}", i, result);
        }

        *alice_nonce += 1;

        if (i + 1) % 100_000 == 0 {
            println!("📊 Progress: {}/{} transfers", i + 1, num_transfers);
        }
    }

    Instant::now() - start_time
}

// /// 只读调用合约，返回 output 字节
// fn call_read(
//     evm: &mut MyEvm,
//     contract: Address,
//     data: &[u8],
//     nonce_counter: &mut u64,
// ) -> Vec<u8> {
//     let tx = TxEnv {
//         caller: ALICE,
//         kind: TxKind::Call(contract),
//         data: Bytes::from(data.to_vec()),
//         value: U256::ZERO,
//         gas_limit: 1_000_000,
//         nonce: *nonce_counter,
//         ..Default::default()
//     };

//     let res = evm.transact_commit(tx).expect("read call failed");
//     if !res.is_success() {
//         panic!("read call revert: {:?}", res);
//     }

//     *nonce_counter += 1;

//     res.output().unwrap_or_default().to_vec()
// }