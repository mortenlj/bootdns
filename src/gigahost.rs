use std::env;
use std::fs;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use netrc_rs::{Machine, Netrc};
use reqwest::blocking::Client;

use crate::dns_provider::Dns;

const USER_AGENT: &str = "bootdns-gigahost/0.1";
const REQ_TIMEOUT: Duration = Duration::from_secs(30);
const API_URL: &str = "https://api.gigahost.no/api/v0/dns/dyndns";
const MACHINE_NAME: &str = "api.gigahost.no";

pub struct Gigahost {
    api_key: String,
    client: Client,
}

impl Gigahost {
    pub(crate) fn new() -> Result<Self> {
        Ok(Self {
            api_key: load_netrc()?,
            client: Client::builder()
                .https_only(true)
                .timeout(Some(REQ_TIMEOUT))
                .user_agent(USER_AGENT)
                .build()
                .context("Failed to build HTTP client")?,
        })
    }
}

impl Dns for Gigahost {
    fn register(&mut self, ipv4: &Ipv4Addr, domain: &str) -> Result<()> {
        debug!(
            "Attempting to register IP {:?} in domain {:?}",
            ipv4, domain
        );
        let hostname = hostname::get()
            .map_err(|_| anyhow!("Unable to get hostname"))?
            .into_string()
            .map_err(|_| anyhow!("Unable to convert hostname to regular string"))?;
        let fqdn = format!("{}.{}", hostname, domain);
        let ip = ipv4.to_string();
        let response = self
            .client
            .get(API_URL)
            .query(&[("hostname", fqdn.as_str()), ("myip", ip.as_str())])
            .bearer_auth(&self.api_key)
            .send()?;
        let status = response.status();
        let body = response.text()?;
        let body = body.trim();
        if status.is_success() && body.starts_with("good") {
            info!("{} updated", fqdn);
        } else if status.is_success() && body.starts_with("nochg") {
            info!("{} is already up to date", fqdn);
        } else {
            match body {
                "nohost" => {
                    return Err(anyhow!(
                        "nohost: hostname/zone not found on the account, zone not on Gigahost nameservers, or not allowed for this API key"
                    ))
                }
                "notfqdn" => return Err(anyhow!("notfqdn: invalid hostname")),
                "badauth" => {
                    return Err(anyhow!(
                        "badauth: user or key lacks read/write DNS access"
                    ))
                }
                "dnserr" => return Err(anyhow!("dnserr: DNS server error")),
                "badagent" => return Err(anyhow!("badagent: invalid IP provided")),
                _ => {
                    return Err(anyhow!(
                        "Unexpected response from Gigahost (status {}): {}",
                        status,
                        body
                    ))
                }
            }
        }
        Ok(())
    }
}

fn load_netrc() -> Result<String> {
    let netrc_file = env::var("NETRC")
        .map(PathBuf::from)
        .or_else(|_| match dirs::home_dir() {
            Some(home) => Ok(home.join(".netrc")),
            None => Err(anyhow!("Unable to locate home directory")),
        })
        .context("Failed to locate .netrc")?;
    let contents =
        fs::read_to_string(netrc_file).context("Failed to read contents of .netrc file")?;
    let netrc = Netrc::parse(contents, false)
        .map_err(|e| anyhow!(e))
        .context("Failed to parse .netrc file")?;
    let machine = find_machine(&netrc)?;
    match &machine.password {
        Some(api_key) => Ok(api_key.clone()),
        None => Err(anyhow!(
            "API key not defined for {:?} in .netrc",
            MACHINE_NAME
        )),
    }
}

fn find_machine(netrc: &Netrc) -> Result<&Machine> {
    netrc
        .machines
        .iter()
        .rfind(|machine| matches!(&machine.name, Some(name) if name == MACHINE_NAME))
        .ok_or(anyhow!(
            "Unable to find credentials for {:?} in .netrc file",
            MACHINE_NAME
        ))
}
