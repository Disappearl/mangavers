//! Ключ выпуска: создаёт пару один раз. Подпись: cargo run --example key -- sign <версия> <zip> <что нового>
use chistovik::{project::hex, update};
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};

fn main() -> anyhow::Result<()> {
    let file = std::path::PathBuf::from(std::env::var("USERPROFILE")?).join(".chistovik").join("release-key.txt");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let sign = args.first().map(String::as_str) == Some("sign");
    if !file.exists() && !sign {
        let mut b = [0u8; 32];
        getrandom::getrandom(&mut b).map_err(|e| anyhow::anyhow!("{e}"))?;
        std::fs::create_dir_all(file.parent().unwrap())?;
        std::fs::write(&file, hex(&b))?;
    }
    let raw: [u8; 32] = update::unhex(&std::fs::read_to_string(&file)?).and_then(|v| v.try_into().ok()).expect("ключ из 64 знаков");
    let key = SigningKey::from_bytes(&raw);
    if !sign {
        println!("{}", hex(key.verifying_key().as_bytes()));
        return Ok(());
    }
    // Выпуск, подписанный не тем ключом, не примет ни одна установленная программа.
    anyhow::ensure!(hex(key.verifying_key().as_bytes()) == include_str!("../release-key.pub").trim(), "ключ не подходит к core/release-key.pub");
    let zip = std::fs::read(&args[2])?;
    let sum = hex(&Sha256::digest(&zip));
    let sig = hex(&key.sign(update::signed_text(&args[1], &sum).as_bytes()).to_bytes());
    println!("{}", serde_json::json!({ "version": args[1], "notes": args.get(3).cloned().unwrap_or_default(), "sha256": sum, "size": zip.len(), "sig": sig }));
    Ok(())
}
