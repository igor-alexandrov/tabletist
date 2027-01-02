//! Recognize a Neon endpoint without resolving it. The hostname is a UI
//! hint only. Authentication and certificate checks still use the original
//! host. Regions follow <https://neon.com/docs/introduction/regions>.

use crate::Driver;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeonEndpoint {
    Direct,
    Pooled,
}

impl NeonEndpoint {
    pub fn of(driver: Driver, host: &str) -> Option<Self> {
        match driver {
            Driver::Postgres => {}
            Driver::MySql
            | Driver::Sqlite
            | Driver::BigQuery
            | Driver::Files
            | Driver::ClickHouse
            | Driver::Redis => {
                return None;
            }
        }
        let host = host.strip_suffix('.').unwrap_or(host);
        if host.len() > 253 || !host.is_ascii() {
            return None;
        }
        let lower = host.to_ascii_lowercase();
        let (label, mut region) = lower.strip_suffix(".neon.tech")?.split_once('.')?;
        if label.len() > 63 {
            return None;
        }
        // Some regions have several cells, for example c-2.us-east-2.
        if let Some(cell) = region.strip_prefix("c-") {
            let (number, rest) = cell.split_once('.')?;
            if number.is_empty() || number.len() > 61 || !number.bytes().all(|c| c.is_ascii_digit())
            {
                return None;
            }
            region = rest;
        }
        if !matches!(
            region,
            "us-east-1.aws"
                | "us-east-2.aws"
                | "us-west-2.aws"
                | "eu-central-1.aws"
                | "eu-west-2.aws"
                | "ap-southeast-1.aws"
                | "ap-southeast-2.aws"
                | "sa-east-1.aws"
                | "eastus2.azure"
                | "westus3.azure"
                | "gwc.azure"
        ) {
            return None;
        }
        let id = label.strip_prefix("ep-")?;
        let (id, kind) = match id.strip_suffix("-pooler") {
            Some(id) => (id, Self::Pooled),
            None => (id, Self::Direct),
        };
        id.split('-')
            .all(|part| !part.is_empty() && part.bytes().all(|c| c.is_ascii_alphanumeric()))
            .then_some(kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neon_recognizes_only_postgres_endpoints() {
        let direct = "ep-still-mud-a12aa123.eastus2.azure.neon.tech";
        let kind = |host: &str| NeonEndpoint::of(Driver::Postgres, host);
        assert_eq!(kind(direct), Some(NeonEndpoint::Direct));
        assert_eq!(
            kind("EP-a-pooler-b.c-2.US-EAST-2.aws.NEON.TECH."),
            Some(NeonEndpoint::Direct)
        );
        assert_eq!(
            kind("ep-tree-123-pooler.us-west-2.aws.neon.tech"),
            Some(NeonEndpoint::Pooled)
        );
        assert_eq!(NeonEndpoint::of(Driver::MySql, direct), None);
        for host in [
            "127.0.0.1",
            "example.com",
            "neon.tech",
            "ep-.us-east-1.aws.neon.tech",
            "ep-a..us-east-1.aws.neon.tech",
            "ep-a.us-east-1.aws.neon.tech.example.org",
            "ep-a@ep-b.us-east-1.aws.neon.tech",
            "ep-a.us-east-1.aws.neon.tech@evil.test",
            "ep-a.c-x.us-east-1.aws.neon.tech",
            "ep-a.c-1.us-east-1.azure.neon.tech",
            "ep-a.example.aws.neon.tech",
            "ep-a-pooler..azure.neon.tech",
            "ep-a.us-east-1.aws.neon.tech..",
            "ep-a-.eastus2.azure.neon.tech",
        ] {
            assert_eq!(kind(host), None, "{host}");
        }
    }
}
