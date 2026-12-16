use anyhow::Result;
use boat_sdk::environments::models::SandboxEnvironment;
use serde_json::{Value, json};

pub fn changed(name: &str, version: Option<i64>, json: bool) {
    if json {
        println!(
            "{}",
            json!({"name":name,"success":true,"versionNumber":version})
        );
    } else if let Some(number) = version {
        println!("{name}: version {number}");
    } else {
        println!("{name}: done");
    }
}

fn summary(env: &SandboxEnvironment) -> Value {
    let versions: Vec<_> = env
        .versions
        .iter()
        .map(|v| {
            json!({"id":v.id,"versionNumber":v.version_number,
        "sandboxCount":v.sandbox_count,"createdAt":v.created_at})
        })
        .collect();
    json!({"id":env.id,"name":env.name,"isDefault":env.is_default,
        "latestVersionNumber":env.latest_version_number,"versions":versions})
}

pub fn list(envs: &[SandboxEnvironment], json: bool) {
    if json {
        println!("{}", Value::Array(envs.iter().map(summary).collect()));
        return;
    }
    println!("DEFAULT\tNAME\tLATEST\tSANDBOXES BY VERSION");
    for env in envs {
        let marker = if env.is_default { "*" } else { "" };
        let versions = env
            .versions
            .iter()
            .filter(|v| v.sandbox_count > 0)
            .map(|v| format!("v{}: {}", v.version_number, v.sandbox_count))
            .collect::<Vec<_>>()
            .join(", ");
        println!(
            "{marker}\t{}\t{}\t{versions}",
            env.name,
            env.latest_version_number.unwrap_or_default()
        );
    }
}

pub fn info(env: &SandboxEnvironment, json: bool) -> Result<()> {
    // Never print raw dotenv parser errors: they contain the offending source line.
    let names = dotenvy::from_read_iter(env.env_contents.expose_secret().as_bytes())
        .map(|item| item.map(|(key, _)| key))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| anyhow::anyhow!("could not parse the environment's variable names"))?;
    let paths: Vec<_> = env.secret_files.iter().map(|f| f.path.as_str()).collect();
    let repos = env.selected_repositories.as_deref().unwrap_or_default();
    if json {
        let mut row = summary(env);
        row["variables"] = json!(names);
        row["secretFiles"] = json!(paths);
        row["repositories"] = Value::Array(
            repos
                .iter()
                .map(|r| json!({"fullName":r.full_name,"baseBranch":r.base_branch}))
                .collect(),
        );
        row["safeForThirdParties"] = json!(env.safe_for_third_parties);
        row["passGithub"] = json!(env.pass_github);
        row["passSecrets"] = json!(env.pass_secrets);
        row["passSandboxCredentials"] = json!(env.pass_sandbox_credentials);
        row["passAgentsCredentials"] = json!(env.pass_agents_credentials);
        row["proxyAiCredentials"] = json!(env.proxy_ai_credentials);
        row["credentialProfileId"] = json!(env.credential_profile_id);
        println!("{row}");
    } else {
        list(std::slice::from_ref(env), false);
        println!("Safe for third parties: {}", env.safe_for_third_parties);
        println!(
            "GitHub: {}  Secrets: {}  Boat credentials: {}  Agent credentials: {}",
            env.pass_github,
            env.pass_secrets,
            env.pass_sandbox_credentials,
            env.pass_agents_credentials
        );
        println!(
            "Credential profile: {}  Proxy AI credentials: {}",
            env.credential_profile_id.as_deref().unwrap_or("default"),
            env.proxy_ai_credentials.unwrap_or_default()
        );
        println!("Variables: {}", names.join(", "));
        println!("Secret files: {}", paths.join(", "));
        for repo in repos {
            println!(
                "Repository: {} ({})",
                repo.full_name.as_deref().unwrap_or("-"),
                repo.base_branch.as_deref().unwrap_or("default branch")
            );
        }
    }
    Ok(())
}
