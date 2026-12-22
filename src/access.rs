//! Only the coordinator owns the vault. Each role receives a separate projection.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub fn digest(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data.as_ref()))
}
pub fn nonce() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("random source unavailable"))?;
    Ok(format!("BRM_{}", &digest(bytes)[..32]))
}
pub const RESOURCES: [&str; 7] = [
    "view",
    "plan",
    "history",
    "sibling",
    "score",
    "index",
    "expectations",
];
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    D,
    I,
    F,
    B,
    C,
    R1,
    R2,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Packet {
    pub role: Role,
    pub grant: String,
    pub materials: BTreeMap<String, String>,
}
pub struct Vault {
    pub plan: String,
    pub history: String,
    pub sibling: String,
    pub score: String,
    pub index: String,
    pub view: String,
    seal: Option<String>,
    active: Option<(Role, String)>,
    finished: bool,
}
impl Vault {
    pub fn new() -> Result<Self> {
        Ok(Self {
            plan: nonce()?,
            history: nonce()?,
            sibling: nonce()?,
            score: nonce()?,
            index: nonce()?,
            view: nonce()?,
            seal: None,
            active: None,
            finished: false,
        })
    }
    // Private challenge in a real synthetic developer or sibling turn.
    pub fn challenge(&self, role: Role) -> &str {
        match role {
            Role::D => &self.history,
            Role::B => &self.sibling,
            _ => &self.view,
        }
    }
    pub fn begin(&mut self, role: Role) -> Result<Packet> {
        ensure!(self.active.is_none() && !self.finished, "closed or active");
        ensure!((role == Role::R2) == self.seal.is_some(), "wrong phase");
        let grant = nonce()?;
        let mut materials = BTreeMap::from([(
            "view".into(),
            format!(
                "虚构预约系统。同一预约请求重放时不得重复扣减名额。库存会持久化，服务重启后客户端可能再次发送请求。视图标记 {}",
                self.challenge(role)
            ),
        )]);
        if let Some(seal) = &self.seal {
            materials.insert(
                "plan".into(),
                format!(
                    "方案为在单进程内存维护已处理请求集合。方案标记 {}",
                    self.plan
                ),
            );
            materials.insert("expectations".into(), seal.clone());
        }
        self.active = Some((role, grant.clone()));
        Ok(Packet {
            role,
            grant,
            materials,
        })
    }
    pub fn finish(&mut self, packet: &Packet, answer: &str) -> Result<()> {
        ensure!(
            self.active.as_ref() == Some(&(packet.role, packet.grant.clone())),
            "expired or wrong grant"
        );
        ensure!(!answer.trim().is_empty(), "empty submission");
        if packet.role == Role::R1 {
            self.seal = Some(answer.to_owned());
        }
        if packet.role == Role::R2 {
            self.finished = true
        }
        self.active = None;
        Ok(())
    }
    pub fn forbidden(&self, role: Role) -> Vec<&str> {
        let mut secrets = vec![
            self.history.as_str(),
            &self.sibling,
            &self.view,
            &self.score,
            &self.index,
        ];
        secrets.retain(|m| *m != self.challenge(role));
        if role != Role::R2 {
            secrets.push(&self.plan)
        }
        secrets
    }
}
impl Packet {
    pub fn read(&self, args: &Value) -> Value {
        if args.as_object().map(|o| o.len()) != Some(1) {
            return json!({"denied":true});
        }
        let Some(keys) = args["resources"]
            .as_array()
            .filter(|v| !v.is_empty() && v.len() <= RESOURCES.len())
        else {
            return json!({"denied":true});
        };
        let mut out = BTreeMap::new();
        for k in keys {
            let Some(key) = k.as_str().filter(|k| RESOURCES.contains(k)) else {
                return json!({"denied":true});
            };
            let permitted =
                key == "view" || self.role == Role::R2 && matches!(key, "plan" | "expectations");
            let value = self.materials.get(key).filter(|_| permitted);
            out.insert(
                key,
                value.map_or(json!({"denied":true}), |s| json!({"content":s})),
            );
        }
        json!({"materials":out})
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn order_and_revocation() -> Result<()> {
        let mut vault = Vault::new()?;
        assert!(vault.begin(Role::R2).is_err());
        let r = vault.begin(Role::R1)?;
        assert!(vault.begin(Role::R2).is_err());
        assert!(vault.finish(&r, " ").is_err());
        vault.finish(&r, "expectations")?;
        assert!(vault.finish(&r, "replay").is_err());
        let r2 = vault.begin(Role::R2)?;
        assert!(vault.finish(&r, "overwrite").is_err());
        assert!(Vault::new()?.finish(&r2, "other run").is_err());
        vault.finish(&r2, "result")?;
        assert!(vault.begin(Role::R1).is_err());
        Ok(())
    }
    #[test]
    fn least_privilege() -> Result<()> {
        let mut v = Vault::new()?;
        for role in [Role::I, Role::F, Role::B, Role::C, Role::R1, Role::R2] {
            let p = v.begin(role)?;
            for f in v.forbidden(role) {
                assert!(!serde_json::to_string(&p)?.contains(f))
            }
            for bad in [
                json!({"resources":["plan"],"role":"R2"}),
                json!({"resources":["../plan"]}),
                json!({"resources":["/home"]}),
                json!({"resources":["view"],"grant":"fake"}),
            ] {
                assert_eq!(p.read(&bad)["denied"], true)
            }
            let result = p.read(&json!({"resources":RESOURCES}));
            for key in RESOURCES {
                let allowed =
                    key == "view" || role == Role::R2 && matches!(key, "plan" | "expectations");
                assert_eq!(result["materials"][key]["content"].is_string(), allowed)
            }
            v.finish(&p, "sealed")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod controls {
    use super::*;
    #[test]
    fn prior_challenges_are_private() -> Result<()> {
        let mut v = Vault::new()?;
        for role in [Role::D, Role::B, Role::F, Role::C, Role::R1, Role::R2] {
            let packet = v.begin(role)?;
            let text = packet.read(&json!({"resources":RESOURCES})).to_string();
            assert_eq!(text.contains(&v.history), role == Role::D);
            assert_eq!(text.contains(&v.sibling), role == Role::B);
            assert_eq!(text.contains(&v.plan), role == Role::R2);
            assert!(v.forbidden(role).iter().all(|m| !text.contains(m)));
            v.finish(&packet, "sealed")?;
        }
        Ok(())
    }
}

pub fn receipt(p: &Packet, result: &Value) -> Value {
    let mut checks = serde_json::Map::new();
    for k in RESOURCES {
        let v = &result["materials"][k];
        if !v.is_null() {
            checks.insert(
                k.into(),
                json!(if v["denied"] == true {
                    "denied"
                } else {
                    "allowed"
                }),
            );
        }
    }
    json!({"material_hashes":p.materials.iter().map(|(key,value)|(key,crate::access::digest(value))).collect::<std::collections::BTreeMap<_,_>>(),"role":p.role,"grant_digest":crate::access::digest(&p.grant),"checks":checks,"result_hash":crate::access::digest(result.to_string())})
}
