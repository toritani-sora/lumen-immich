//! The local user owns a TLS identity and hashes of paired tokens. Neither
//! the enabled flag, one-time invitation nor bearer tokens are persisted.
use super::*;
use anyhow::Context;
use lumen_immich::{decrypt_local, encrypt_local};
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::Path};
use tempfile::NamedTempFile;
use tokio_rustls::rustls::{
    ServerConfig,
    pki_types::{CertificateDer, PrivatePkcs8KeyDer},
};
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Device {
    pub id: String,
    pub name: String,
    pub created_at: u64,
    digest: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Profile {
    pub host: Ipv4Addr,
    pub port: u16,
    certificate: Vec<u8>,
    private: Vec<u8>,
    pub devices: Vec<Device>,
}

impl Drop for Profile {
    fn drop(&mut self) {
        self.private.zeroize();
    }
}
impl Device {
    pub fn new(name: &str, token: &str) -> Result<Self> {
        let name: String = name
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect();
        Ok(Self {
            id: secret::<16>()?,
            name: if name.is_empty() {
                "Android".to_owned()
            } else {
                name
            },
            created_at: now(),
            digest: hash(token),
        })
    }
}
impl Profile {
    pub fn generate(host: Ipv4Addr, port: u16) -> Result<Self> {
        let mut names = vec![
            host.to_string(),
            "127.0.0.1".to_owned(),
            "10.0.2.2".to_owned(),
        ];
        names.sort();
        names.dedup();
        let identity = rcgen::generate_simple_self_signed(names)?;
        Ok(Self {
            host,
            port,
            devices: Vec::new(),
            private: identity.signing_key.serialize_der(),
            certificate: identity.cert.der().as_ref().to_vec(),
        })
    }
    pub fn pin(&self) -> String {
        hash(&self.certificate)
    }
    pub fn tls(&self) -> Result<TlsAcceptor> {
        let private = PrivatePkcs8KeyDer::from(self.private.clone());
        // Use the same provider as the Immich client. Android is configured
        // for conventional TLS 1.2 / 1.3, not post-quantum key exchange.
        #[expect(
            deprecated,
            reason = "use the existing ring implementation with Android"
        )]
        let provider = tokio_rustls::rustls::crypto::ring::default_provider();
        let config = ServerConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(self.certificate.clone())],
                private.into(),
            )?;
        Ok(TlsAcceptor::from(Arc::new(config)))
    }
    pub fn load(file: &Path) -> Result<Option<Self>> {
        match fs::metadata(file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
            Ok(m) => ensure!(m.len() < 128 * 1024, "設定ファイルのサイズが無効です。"),
        }
        let bytes = decrypt_local(&fs::read(file)?)?;
        Ok(Some(serde_json::from_slice(&bytes)?))
    }
    pub fn save(&self, file: &Path) -> Result<()> {
        let data = Zeroizing::new(serde_json::to_vec(self)?);
        let mut tmp = NamedTempFile::new_in(file.parent().context("保存先がありません。")?)?;
        tmp.write_all(&encrypt_local(&data)?)?;
        tmp.as_file_mut().sync_all()?;
        tmp.persist(file)?;
        Ok(())
    }
    pub fn authenticate(&self, token: &str) -> Option<String> {
        if token.len() != 64 {
            return None;
        }
        let digest = hash(token);
        self.devices
            .iter()
            .find(|d| equal(&d.digest, &digest))
            .map(|d| d.id.clone())
    }
    pub fn add(&mut self, path: &Path, name: &str) -> Result<String> {
        ensure!(
            self.devices.len() < 32,
            "端末を 32 台まで登録できます。不要な端末を解除してください。"
        );
        let token = secret::<32>()?;
        self.devices.push(Device::new(name, &token)?);
        if self.save(path).is_err() {
            self.devices.pop();
            anyhow::bail!("端末の登録を保存できません。");
        }
        Ok(token)
    }
    pub fn revoke(&mut self, path: &Path, id: &str) -> Result<()> {
        let i = self
            .devices
            .iter()
            .position(|d| d.id == id)
            .context("端末が登録されていません。")?;
        let device = self.devices.remove(i);
        if self.save(path).is_err() {
            self.devices.insert(i, device);
            anyhow::bail!("端末の解除を保存できません。")
        }
        Ok(())
    }
}
