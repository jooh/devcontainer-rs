//! Native image build orchestration for image, Dockerfile, and feature flows.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::commands::common;
use crate::commands::configuration;

use super::compose;
use super::container;
use super::context::ResolvedConfig;
use super::engine;
use super::paths::{resolve_relative, unique_temp_path};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BuildStage {
    Intermediate,
    Terminal,
}

pub(crate) fn runtime_image_name(
    resolved: &ResolvedConfig,
    args: &[String],
) -> Result<String, String> {
    let feature_support = configuration::resolve_feature_support(
        args,
        &resolved.workspace_folder,
        &resolved.config_file,
        &resolved.configuration,
    );
    let has_native_features = feature_support?.is_some();
    if compose::uses_compose_config(&resolved.configuration) {
        compose::build_service(resolved, args)
    } else if has_build_definition(&resolved.configuration) || has_native_features {
        build_image(resolved, args)
    } else if let Some(image) = resolved.configuration.get("image").and_then(Value::as_str) {
        pull_source_image_if_requested(args, image)?;
        Ok(image.to_string())
    } else {
        Err(
            "Unsupported configuration: only image and build-based configs are supported natively"
                .to_string(),
        )
    }
}

pub(crate) fn build_image(resolved: &ResolvedConfig, args: &[String]) -> Result<String, String> {
    validate_build_output_options(args)?;
    if compose::uses_compose_config(&resolved.configuration) {
        return compose::build_service(resolved, args);
    }

    let feature_support = configuration::resolve_feature_support(
        args,
        &resolved.workspace_folder,
        &resolved.config_file,
        &resolved.configuration,
    );
    let feature_support = feature_support?;
    if !has_build_definition(&resolved.configuration) {
        let Some(image) = resolved
            .configuration
            .get("image")
            .and_then(Value::as_str)
            .map(|value| value.to_string())
        else {
            return Err(
                "Unsupported configuration: only image and build-based configs are supported natively"
                    .to_string(),
            );
        };
        return if let Some(feature_support) = feature_support {
            let lockfile_validation = configuration::validate_native_lockfile(
                args,
                &resolved.config_file,
                &resolved.configuration,
                &feature_support,
            );
            lockfile_validation?;
            let image_name = image_name_arg_or_default(args, &resolved.workspace_folder);
            let built = build_feature_image(
                args,
                &image_name,
                &image,
                &feature_support.installations,
                engine::pull_always_requested(args),
            )?;
            maybe_push_image(args, &built)?;
            let lockfile_update = configuration::ensure_native_lockfile(
                args,
                &resolved.config_file,
                &resolved.configuration,
                &feature_support,
            );
            lockfile_update?;
            Ok(built)
        } else {
            pull_source_image_if_requested(args, &image)?;
            Ok(image)
        };
    }

    let image_name = image_name_arg_or_default(args, &resolved.workspace_folder);
    if let Some(feature_support) = feature_support {
        let lockfile_validation = configuration::validate_native_lockfile(
            args,
            &resolved.config_file,
            &resolved.configuration,
            &feature_support,
        );
        lockfile_validation?;
        let base_image = format!("{image_name}-base");
        build_base_image(resolved, args, &base_image, BuildStage::Intermediate)?;
        let installations = &feature_support.installations;
        let built = build_feature_image(args, &image_name, &base_image, installations, false)?;
        maybe_push_image(args, &built)?;
        let lockfile_update = configuration::ensure_native_lockfile(
            args,
            &resolved.config_file,
            &resolved.configuration,
            &feature_support,
        );
        lockfile_update?;
        return Ok(built);
    }

    build_base_image(resolved, args, &image_name, BuildStage::Terminal)?;
    maybe_push_image(args, &image_name)?;
    Ok(image_name)
}

fn build_base_image(
    resolved: &ResolvedConfig,
    args: &[String],
    image_name: &str,
    stage: BuildStage,
) -> Result<(), String> {
    let build = resolved
        .configuration
        .get("build")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let config_root = resolved
        .config_file
        .parent()
        .unwrap_or(resolved.workspace_folder.as_path());
    let dockerfile = build
        .get("dockerfile")
        .or_else(|| build.get("dockerFile"))
        .and_then(Value::as_str)
        .unwrap_or("Dockerfile");
    let dockerfile_path = resolve_relative(config_root, dockerfile);
    let context_path = build
        .get("context")
        .and_then(Value::as_str)
        .filter(|context| !context.is_empty())
        .map(|context| resolve_relative(config_root, context))
        .unwrap_or_else(|| {
            dockerfile_path
                .parent()
                .unwrap_or(config_root)
                .to_path_buf()
        });
    let mut engine_args = engine_build_args(args, image_name, &dockerfile_path, stage);
    if !common::has_flag(args, "--no-cache") && !common::has_flag(args, "--build-no-cache") {
        let config_caches = match build.get("cacheFrom") {
            Some(Value::String(cache)) if !cache.is_empty() => vec![cache.as_str()],
            Some(Value::Array(caches)) => caches.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        let cli_caches = common::parse_option_values(args, "--cache-from");
        append_cache_from(
            args,
            &mut engine_args,
            cli_caches.iter().map(String::as_str).chain(config_caches),
        );
    }
    if engine::pull_always_requested(args) {
        engine_args.push("--pull".to_string());
    }
    if let Some(build_args) = build.get("args").and_then(Value::as_object) {
        for (key, value) in build_args {
            if let Some(value) = value.as_str() {
                engine_args.push("--build-arg".to_string());
                engine_args.push(format!("{key}={value}"));
            }
        }
    }
    engine_args.push(context_path.display().to_string());

    let result = engine::run_engine(args, engine_args)?;
    if result.status_code != 0 {
        return Err(engine::stderr_or_stdout(&result));
    }

    Ok(())
}

pub(crate) fn build_feature_image(
    args: &[String],
    image_name: &str,
    base_image: &str,
    installations: &[configuration::FeatureInstallation],
    pull_base_image: bool,
) -> Result<String, String> {
    if pull_base_image {
        pull_source_image_if_requested(args, base_image)?;
    }
    let image_user = container::inspect_image_user(args, base_image)?;
    let build_context_dir = unique_feature_build_dir();
    fs::create_dir_all(&build_context_dir).map_err(|error| error.to_string())?;
    let dockerfile_path =
        write_feature_dockerfile(args, &build_context_dir, base_image, installations)?;
    let mut engine_args =
        engine_build_args(args, image_name, &dockerfile_path, BuildStage::Terminal);
    if !common::has_flag(args, "--no-cache") && !common::has_flag(args, "--build-no-cache") {
        let caches = common::parse_option_values(args, "--cache-from");
        append_cache_from(args, &mut engine_args, caches.iter().map(String::as_str));
    }
    engine_args.extend([
        "--build-arg".to_string(),
        format!("_DEV_CONTAINERS_IMAGE_USER={image_user}"),
    ]);
    engine_args.push(build_context_dir.display().to_string());

    let result = engine::run_engine(args, engine_args);
    let cleanup = fs::remove_dir_all(&build_context_dir);
    let result = result?;
    if result.status_code != 0 {
        return Err(engine::stderr_or_stdout(&result));
    }
    cleanup.map_err(|error| error.to_string())?;
    Ok(image_name.to_string())
}

fn pull_source_image_if_requested(args: &[String], image_name: &str) -> Result<(), String> {
    if !engine::pull_always_requested(args) {
        return Ok(());
    }
    let result = engine::run_engine(args, vec!["pull".to_string(), image_name.to_string()])?;
    if result.status_code != 0 {
        return Err(engine::stderr_or_stdout(&result));
    }
    Ok(())
}

fn maybe_push_image(args: &[String], image_name: &str) -> Result<(), String> {
    if !push_requested(args) {
        return Ok(());
    }

    let push_result = engine::run_engine(args, vec!["push".to_string(), image_name.to_string()])?;
    if push_result.status_code != 0 {
        return Err(engine::stderr_or_stdout(&push_result));
    }

    Ok(())
}

fn validate_build_output_options(args: &[String]) -> Result<(), String> {
    if common::parse_option_value(args, "--output").is_some() && push_requested(args) {
        return Err("--push true cannot be used with --output.".to_string());
    }
    Ok(())
}

fn push_requested(args: &[String]) -> bool {
    common::parse_bool_option(args, "--push", false)
}

fn write_feature_dockerfile(
    args: &[String],
    build_context_dir: &Path,
    base_image: &str,
    installations: &[configuration::FeatureInstallation],
) -> Result<PathBuf, String> {
    let dockerfile_path = build_context_dir.join("Dockerfile");
    let mut dockerfile = format!("{}FROM {base_image}\nUSER root\n", dockerfile_prefix(args));
    for (index, installation) in installations.iter().enumerate() {
        let feature_name = configuration::feature_installation_name(installation);
        let destination = format!("feature-{index}-{feature_name}");
        let copied_feature_dir = build_context_dir.join(&destination);
        configuration::materialize_feature_installation(installation, &copied_feature_dir)?;
        let install_path = format!("/tmp/devcontainer-features/{destination}");
        dockerfile.push_str(&format!("COPY {destination} {install_path}\n"));
        let env_assignments = installation
            .env
            .iter()
            .map(|(key, value)| format!("{key}={}", shell_single_quote(value)))
            .collect::<Vec<_>>()
            .join(" ");
        let command = if env_assignments.is_empty() {
            "chmod +x install.sh && ./install.sh".to_string()
        } else {
            format!("chmod +x install.sh && {env_assignments} ./install.sh")
        };
        dockerfile.push_str(&format!(
            "RUN cd {install_path} && /bin/sh -lc {}\n",
            shell_single_quote(&command)
        ));
    }
    dockerfile.push_str("ARG _DEV_CONTAINERS_IMAGE_USER=root\nUSER $_DEV_CONTAINERS_IMAGE_USER\n");
    fs::write(&dockerfile_path, dockerfile).map_err(|error| error.to_string())?;
    Ok(dockerfile_path)
}

fn dockerfile_prefix(args: &[String]) -> &'static str {
    if common::runtime_options(args).omit_syntax_directive {
        ""
    } else {
        "# syntax=docker/dockerfile:1.4\n"
    }
}

fn engine_build_args(
    args: &[String],
    image_name: &str,
    dockerfile_path: &Path,
    stage: BuildStage,
) -> Vec<String> {
    let mut engine_args = vec![
        "build".to_string(),
        "--tag".to_string(),
        image_name.to_string(),
        "--file".to_string(),
        dockerfile_path.display().to_string(),
    ];
    let cache_to_values = common::parse_option_values(args, "--cache-to");
    if common::has_flag(args, "--no-cache") || common::has_flag(args, "--build-no-cache") {
        engine_args.push("--no-cache".to_string());
    }
    for value in &cache_to_values {
        engine_args.push("--cache-to".to_string());
        engine_args.push(value.clone());
    }
    if !cache_to_values
        .iter()
        .any(|value| is_buildx_cache_to_inline(Some(value)))
    {
        engine_args.push("--build-arg".to_string());
        engine_args.push("BUILDKIT_INLINE_CACHE=1".to_string());
    }
    for value in common::parse_option_values(args, "--label") {
        engine_args.push("--label".to_string());
        engine_args.push(value);
    }
    if let Some(platform) = common::parse_option_value(args, "--platform") {
        engine_args.push("--platform".to_string());
        engine_args.push(platform);
    }
    if let (BuildStage::Terminal, Some(output)) =
        (stage, common::parse_option_value(args, "--output"))
    {
        engine_args.push("--output".to_string());
        engine_args.push(output);
    }
    engine_args
}

fn append_cache_from<'a>(
    args: &[String],
    engine_args: &mut Vec<String>,
    caches: impl Iterator<Item = &'a str>,
) {
    let mut caches = caches.peekable();
    if caches.peek().is_none() {
        return;
    }
    if engine::is_wslc(args) {
        eprintln!("Ignoring the cache images, WSL containers do not support --cache-from.");
        return;
    }
    for cache in caches {
        engine_args.extend(["--cache-from".to_string(), cache.to_string()]);
    }
}

fn is_buildx_cache_to_inline(buildx_cache_to: Option<&str>) -> bool {
    let Some(buildx_cache_to) = buildx_cache_to else {
        return false;
    };
    let mut value = buildx_cache_to;
    while let Some(index) = value.to_ascii_lowercase().find("type") {
        value = &value[index + "type".len()..];
        let trimmed = value.trim_start();
        let Some(after_equals) = trimmed.strip_prefix('=') else {
            value = trimmed.get(1..).unwrap_or_default();
            continue;
        };
        let target = after_equals.trim_start();
        if target_has_inline_prefix(target) {
            return true;
        }
        value = target;
    }
    false
}

fn target_has_inline_prefix(target: &str) -> bool {
    match target.get(.."inline".len()) {
        Some(prefix) => prefix.eq_ignore_ascii_case("inline"),
        None => false,
    }
}

fn image_name_arg_or_default(args: &[String], workspace_folder: &Path) -> String {
    match common::parse_option_value(args, "--image-name") {
        Some(image_name) => image_name,
        None => default_image_name(workspace_folder),
    }
}

fn unique_feature_build_dir() -> PathBuf {
    unique_temp_path("devcontainer-feature-build", None)
}

fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

fn default_image_name(workspace_folder: &Path) -> String {
    let basename = workspace_folder
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("workspace")
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else {
                '-'
            }
        })
        .collect::<String>();
    format!("devcontainer-{basename}")
}

fn has_build_definition(configuration: &Value) -> bool {
    configuration
        .get("build")
        .is_some_and(|value| value.is_object())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use serde_json::json;

    use crate::runtime::context::ResolvedConfig;
    use crate::test_support::{unique_temp_dir, write_executable_script};

    use super::{
        build_base_image, build_feature_image, build_image, default_image_name, dockerfile_prefix,
        engine_build_args, has_build_definition, is_buildx_cache_to_inline, maybe_push_image,
        runtime_image_name, shell_single_quote, BuildStage,
    };

    fn contains_arg(args: &[String], expected: &str) -> bool {
        args.iter().any(|arg| arg == expected)
    }

    fn resolved_config(root: &Path, configuration: serde_json::Value) -> ResolvedConfig {
        let config_dir = root.join(".devcontainer");
        fs::create_dir_all(&config_dir).expect("config dir");
        let config_file = config_dir.join("devcontainer.json");
        fs::write(&config_file, configuration.to_string()).expect("config");
        ResolvedConfig {
            workspace_folder: root.to_path_buf(),
            config_file,
            configuration,
        }
    }

    fn write_engine_script(root: &Path, script: &str) -> PathBuf {
        fs::create_dir_all(root).expect("engine root");
        let path = root.join("engine");
        write_executable_script(&path, script);
        path
    }

    fn write_local_feature(root: &Path, id: &str, options: serde_json::Value) -> PathBuf {
        let feature_dir = root.join(id);
        fs::create_dir_all(&feature_dir).expect("feature dir");
        fs::write(
            feature_dir.join("devcontainer-feature.json"),
            json!({
                "id": id,
                "version": "1.0.0",
                "name": id,
                "options": options
            })
            .to_string(),
        )
        .expect("feature manifest");
        fs::write(feature_dir.join("install.sh"), "#!/bin/sh\nexit 0\n").expect("install script");
        feature_dir
    }

    #[test]
    fn is_buildx_cache_to_inline_matches_upstream_cases() {
        assert!(!is_buildx_cache_to_inline(None));
        assert!(!is_buildx_cache_to_inline(Some("")));

        assert!(is_buildx_cache_to_inline(Some("type=inline")));
        assert!(is_buildx_cache_to_inline(Some("type = inline")));
        assert!(is_buildx_cache_to_inline(Some("type=INLINE")));
        assert!(is_buildx_cache_to_inline(Some(
            "mode=max,type=inline,compression=zstd"
        )));
        assert!(is_buildx_cache_to_inline(Some("type,type=inline")));

        assert!(!is_buildx_cache_to_inline(Some("type=registry")));
        assert!(!is_buildx_cache_to_inline(Some("type=local")));
        assert!(!is_buildx_cache_to_inline(Some("inline")));
    }

    #[test]
    fn engine_build_args_adds_inline_cache_build_arg_by_default() {
        let engine_args = engine_build_args(
            &[],
            "example/native:test",
            Path::new("Dockerfile"),
            BuildStage::Terminal,
        );

        assert!(contains_arg(&engine_args, "--build-arg"));
        assert!(contains_arg(&engine_args, "BUILDKIT_INLINE_CACHE=1"));
    }

    #[test]
    fn engine_build_args_suppresses_inline_cache_build_arg_for_inline_cache_to() {
        let engine_args = engine_build_args(
            &[
                "--cache-to".to_string(),
                "mode=max,type=inline,compression=zstd".to_string(),
            ],
            "example/native:test",
            Path::new("Dockerfile"),
            BuildStage::Terminal,
        );

        assert!(contains_arg(&engine_args, "--cache-to"));
        assert!(contains_arg(
            &engine_args,
            "mode=max,type=inline,compression=zstd"
        ));
        assert!(!contains_arg(&engine_args, "BUILDKIT_INLINE_CACHE=1"));
    }

    #[test]
    fn engine_build_args_keeps_inline_cache_build_arg_for_non_inline_cache_to() {
        let engine_args = engine_build_args(
            &[
                "--cache-to".to_string(),
                "type=registry,ref=ghcr.io/example/cache:latest".to_string(),
            ],
            "example/native:test",
            Path::new("Dockerfile"),
            BuildStage::Terminal,
        );

        assert!(contains_arg(&engine_args, "--cache-to"));
        assert!(contains_arg(
            &engine_args,
            "type=registry,ref=ghcr.io/example/cache:latest"
        ));
        assert!(contains_arg(&engine_args, "BUILDKIT_INLINE_CACHE=1"));
    }

    #[test]
    fn engine_build_args_treats_any_inline_cache_to_as_inline() {
        let engine_args = engine_build_args(
            &[
                "--cache-to".to_string(),
                "type=registry,ref=ghcr.io/example/cache:latest".to_string(),
                "--cache-to".to_string(),
                "type=inline".to_string(),
            ],
            "example/native:test",
            Path::new("Dockerfile"),
            BuildStage::Terminal,
        );

        assert!(!contains_arg(&engine_args, "BUILDKIT_INLINE_CACHE=1"));
    }

    #[test]
    fn engine_build_args_include_cache_label_platform_and_no_cache_flags() {
        let engine_args = engine_build_args(
            &[
                "--build-no-cache".to_string(),
                "--cache-from".to_string(),
                "type=registry,ref=ghcr.io/example/cache:old".to_string(),
                "--cache-to".to_string(),
                "type=registry,ref=ghcr.io/example/cache:new".to_string(),
                "--label".to_string(),
                "devcontainer.test=true".to_string(),
                "--platform".to_string(),
                "linux/arm64".to_string(),
            ],
            "example/native:test",
            Path::new("Dockerfile"),
            BuildStage::Terminal,
        );

        assert!(contains_arg(&engine_args, "--no-cache"));
        assert!(!contains_arg(&engine_args, "--cache-from"));
        assert!(contains_arg(&engine_args, "--cache-to"));
        assert!(contains_arg(
            &engine_args,
            "type=registry,ref=ghcr.io/example/cache:new"
        ));
        assert!(contains_arg(&engine_args, "--label"));
        assert!(contains_arg(&engine_args, "devcontainer.test=true"));
        assert!(contains_arg(&engine_args, "--platform"));
        assert!(contains_arg(&engine_args, "linux/arm64"));
    }

    #[test]
    fn build_helpers_cover_prefix_names_and_config_detection() {
        assert_eq!(dockerfile_prefix(&[]), "# syntax=docker/dockerfile:1.4\n");
        assert_eq!(
            dockerfile_prefix(&["--omit-syntax-directive".to_string()]),
            ""
        );
        assert_eq!(shell_single_quote("it's ok"), "'it'\"'\"'s ok'");
        assert_eq!(
            default_image_name(Path::new("/tmp/My Workspace!")),
            "devcontainer-My-Workspace-"
        );
        assert!(has_build_definition(&json!({
            "build": {}
        })));
        assert!(!has_build_definition(&json!({
            "build": "Dockerfile"
        })));
    }

    #[test]
    fn runtime_image_name_returns_plain_image_configs_without_building() {
        let root = unique_temp_dir("devcontainer-runtime-image-name");
        let resolved = resolved_config(
            &root,
            json!({
                "image": "debian:bookworm"
            }),
        );

        assert_eq!(
            runtime_image_name(&resolved, &[])
                .expect("image name")
                .as_str(),
            "debian:bookworm"
        );
    }

    #[test]
    fn runtime_image_name_pull_always_refreshes_plain_source_images() {
        let root = unique_temp_dir("devcontainer-runtime-image-name-pull");
        let resolved = resolved_config(
            &root,
            json!({
                "image": "debian:bookworm"
            }),
        );
        let log = root.join("engine.log");
        let engine = write_engine_script(
            &root,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexit 0\n",
                log.display()
            ),
        );
        let args = vec![
            "--docker-path".to_string(),
            engine.display().to_string(),
            "--pull-always=true".to_string(),
        ];

        assert_eq!(
            runtime_image_name(&resolved, &args).expect("image name"),
            "debian:bookworm"
        );
        assert_eq!(
            fs::read_to_string(log).expect("engine log"),
            "pull debian:bookworm\n"
        );
    }

    #[test]
    fn runtime_image_name_reports_pull_failures_for_plain_source_images() {
        let root = unique_temp_dir("devcontainer-runtime-image-name-pull-failure");
        let resolved = resolved_config(
            &root,
            json!({
                "image": "debian:bookworm"
            }),
        );
        let engine = write_engine_script(
            &root,
            "#!/bin/sh\necho source image pull failed >&2\nexit 23\n",
        );

        let error = runtime_image_name(
            &resolved,
            &[
                "--docker-path".to_string(),
                engine.display().to_string(),
                "--pull-always".to_string(),
            ],
        )
        .expect_err("source image pull failure");

        assert_eq!(error, "source image pull failed");
    }

    #[test]
    fn pull_always_refreshes_remote_build_bases_without_pulling_generated_feature_tags() {
        let root = unique_temp_dir("devcontainer-build-feature-pull");
        write_local_feature(&root, "local-feature", json!({}));
        let resolved = resolved_config(
            &root,
            json!({
                "build": { "dockerfile": "Dockerfile" },
                "features": { "../local-feature": {} }
            }),
        );
        fs::write(
            root.join(".devcontainer").join("Dockerfile"),
            "FROM debian:bookworm\n",
        )
        .expect("dockerfile");
        let log = root.join("engine.log");
        let engine = write_engine_script(
            &root,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexit 0\n",
                log.display()
            ),
        );
        let args = vec![
            "--docker-path".to_string(),
            engine.display().to_string(),
            "--image-name".to_string(),
            "example/featured:test".to_string(),
            "--pull-always".to_string(),
        ];

        assert_eq!(
            build_image(&resolved, &args).expect("featured image"),
            "example/featured:test"
        );
        let log = fs::read_to_string(log).expect("engine log");
        let builds = log
            .lines()
            .filter(|line| line.starts_with("build "))
            .collect::<Vec<_>>();
        assert_eq!(builds.len(), 2, "{log}");
        assert!(builds[0].contains("--pull"), "{log}");
        assert!(!builds[1].contains("--pull"), "{log}");
    }

    #[test]
    fn pull_always_refreshes_remote_image_under_feature_builds() {
        let root = unique_temp_dir("devcontainer-image-feature-pull");
        write_local_feature(&root, "local-feature", json!({}));
        let resolved = resolved_config(
            &root,
            json!({
                "image": "debian:bookworm",
                "features": { "../local-feature": {} }
            }),
        );
        let log = root.join("engine.log");
        let engine = write_engine_script(
            &root,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexit 0\n",
                log.display()
            ),
        );
        let args = vec![
            "--docker-path".to_string(),
            engine.display().to_string(),
            "--image-name".to_string(),
            "example/featured:test".to_string(),
            "--pull-always".to_string(),
        ];

        build_image(&resolved, &args).expect("feature image");
        let log = fs::read_to_string(log).expect("engine log");
        assert!(log.contains("pull debian:bookworm"), "{log}");
        assert!(log.contains("build --tag example/featured:test"), "{log}");
        assert!(!log.contains("--pull"), "{log}");
    }

    #[test]
    fn build_image_propagates_feature_build_failures_for_image_configs() {
        let root = unique_temp_dir("devcontainer-image-feature-build-failure");
        write_local_feature(&root, "local-feature", json!({}));
        let resolved = resolved_config(
            &root,
            json!({
                "image": "debian:bookworm",
                "features": { "../local-feature": {} }
            }),
        );
        let engine = write_engine_script(
            &root,
            "#!/bin/sh\necho feature image build failed >&2\nexit 17\n",
        );

        let error = build_image(
            &resolved,
            &[
                "--docker-path".to_string(),
                engine.display().to_string(),
                "--image-name".to_string(),
                "example/featured:test".to_string(),
            ],
        )
        .expect_err("feature image build failure");

        assert_eq!(error, "feature image build failed");
    }

    #[test]
    fn runtime_image_name_reports_unsupported_configs() {
        let root = unique_temp_dir("devcontainer-runtime-image-name-unsupported");
        let resolved = resolved_config(&root, json!({}));

        let error = runtime_image_name(&resolved, &[]).expect_err("unsupported config");

        assert!(error.contains("Unsupported configuration"), "{error}");
    }

    #[test]
    fn runtime_image_name_reports_feature_resolution_errors() {
        let root = unique_temp_dir("devcontainer-runtime-image-name-feature-error");
        let resolved = resolved_config(
            &root,
            json!({
                "image": "debian:bookworm",
                "features": {
                    "../missing-feature": {}
                }
            }),
        );

        let error = runtime_image_name(&resolved, &[]).expect_err("missing feature");

        assert!(error.contains("No such file"), "{error}");
    }

    #[test]
    fn runtime_image_name_delegates_compose_configs() {
        let root = unique_temp_dir("devcontainer-runtime-compose-image-name");
        let config_dir = root.join(".devcontainer");
        fs::create_dir_all(&config_dir).expect("config dir");
        fs::write(
            config_dir.join("docker-compose.yml"),
            "services:\n  app:\n    image: example/compose:test\n    build:\n      context: .\n",
        )
        .expect("compose file");
        let resolved = resolved_config(
            &root,
            json!({
                "dockerComposeFile": "docker-compose.yml",
                "service": "app"
            }),
        );
        let engine = write_engine_script(
            &root,
            r#"#!/bin/sh
set -eu
if [ "$1" = "compose" ]; then
  shift
  while [ "$#" -gt 0 ]; do
    case "${1:-}" in
      --project-name|-f) shift 2 ;;
      version) exit 0 ;;
      build) exit 0 ;;
      *) shift ;;
    esac
  done
fi
exit 0
"#,
        );
        let args = vec!["--docker-path".to_string(), engine.display().to_string()];

        assert_eq!(
            runtime_image_name(&resolved, &args)
                .expect("compose image name")
                .as_str(),
            "example/compose:test"
        );
    }

    #[test]
    fn runtime_image_name_delegates_build_configs_to_native_build() {
        let root = unique_temp_dir("devcontainer-runtime-build-image-name");
        let resolved = resolved_config(
            &root,
            json!({
                "build": {
                    "dockerFile": "Dockerfile",
                    "context": "."
                }
            }),
        );
        fs::write(
            root.join(".devcontainer").join("Dockerfile"),
            "FROM debian:bookworm\n",
        )
        .expect("dockerfile");
        let log = root.join("engine.log");
        let engine = write_engine_script(
            &root,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexit 0\n",
                log.display()
            ),
        );
        let args = vec![
            "--docker-path".to_string(),
            engine.display().to_string(),
            "--image-name".to_string(),
            "example/native:test".to_string(),
        ];

        let image = runtime_image_name(&resolved, &args).expect("built image");

        assert_eq!(image, "example/native:test");
        let log = fs::read_to_string(log).expect("engine log");
        assert!(log.contains("build --tag example/native:test"), "{log}");
    }

    #[test]
    fn build_image_delegates_compose_configs() {
        let root = unique_temp_dir("devcontainer-build-compose-image");
        fs::create_dir_all(&root).expect("workspace root");
        fs::write(
            root.join("docker-compose.yml"),
            "services:\n  app:\n    image: example/compose:test\n",
        )
        .expect("compose file");
        let resolved = resolved_config(
            &root,
            json!({
                "dockerComposeFile": "../docker-compose.yml",
                "service": "app"
            }),
        );

        assert_eq!(
            build_image(&resolved, &[]).expect("compose image"),
            "example/compose:test"
        );
    }

    #[test]
    fn build_image_returns_plain_image_without_build_definition() {
        let root = unique_temp_dir("devcontainer-build-image-plain");
        let resolved = resolved_config(
            &root,
            json!({
                "image": "debian:bookworm"
            }),
        );

        assert_eq!(
            build_image(&resolved, &[]).expect("plain image").as_str(),
            "debian:bookworm"
        );
    }

    #[test]
    fn build_image_reports_missing_image_and_build_definition() {
        let root = unique_temp_dir("devcontainer-build-image-unsupported");
        let resolved = resolved_config(&root, json!({}));

        let error = build_image(&resolved, &[]).expect_err("unsupported config");

        assert!(error.contains("Unsupported configuration"), "{error}");
    }

    #[test]
    fn build_image_reports_feature_resolution_errors() {
        let root = unique_temp_dir("devcontainer-build-image-feature-error");
        let resolved = resolved_config(
            &root,
            json!({
                "image": "debian:bookworm",
                "features": {
                    "../missing-feature": {}
                }
            }),
        );

        let error = build_image(&resolved, &[]).expect_err("missing feature");

        assert!(error.contains("No such file"), "{error}");
    }

    #[test]
    fn build_image_reports_base_engine_failures() {
        let root = unique_temp_dir("devcontainer-build-base-failure");
        let resolved = resolved_config(
            &root,
            json!({
                "build": {
                    "dockerfile": "Dockerfile"
                }
            }),
        );
        fs::write(
            root.join(".devcontainer").join("Dockerfile"),
            "FROM debian:bookworm\n",
        )
        .expect("dockerfile");
        let engine = write_engine_script(
            &root,
            r#"#!/bin/sh
set -eu
if [ "$1" = "build" ]; then
  echo "base build rejected" >&2
  exit 23
fi
exit 0
"#,
        );
        let args = vec!["--docker-path".to_string(), engine.display().to_string()];

        let error = build_image(&resolved, &args).expect_err("base build failure");

        assert_eq!(error, "base build rejected");
    }

    #[test]
    fn build_image_reports_engine_spawn_failures() {
        let root = unique_temp_dir("devcontainer-build-spawn-failure");
        let resolved = resolved_config(
            &root,
            json!({
                "build": {
                    "dockerfile": "Dockerfile"
                }
            }),
        );
        fs::write(
            root.join(".devcontainer").join("Dockerfile"),
            "FROM debian:bookworm\n",
        )
        .expect("dockerfile");
        let missing_engine = root.join("missing-engine");
        let args = vec![
            "--docker-path".to_string(),
            missing_engine.display().to_string(),
        ];

        let error = build_image(&resolved, &args).expect_err("engine spawn failure");

        assert!(error.contains("missing-engine"), "{error}");
    }

    #[test]
    fn build_base_image_defaults_context_to_dockerfile_parent() {
        let root = unique_temp_dir("devcontainer-build-context");
        let config_root = root.join(".devcontainer");
        let cases = [
            (
                json!({"dockerfile": "../dev/Dockerfile"}),
                config_root.join("../dev"),
            ),
            (
                json!({"dockerfile": root.join("dev/Dockerfile")}),
                root.join("dev"),
            ),
            (
                json!({"dockerfile": "../dev/Dockerfile", "context": ""}),
                config_root.join("../dev"),
            ),
            (
                json!({"dockerfile": "../dev/Dockerfile", "context": "."}),
                config_root.join("."),
            ),
            (
                json!({"dockerfile": "../dev/Dockerfile", "context": "../dev"}),
                config_root.join("../dev"),
            ),
            (json!({"dockerfile": "Dockerfile"}), config_root.clone()),
        ];
        let log = root.join("engine.log");
        let engine = write_engine_script(
            &root,
            &format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n", log.display()),
        );
        let args = ["--docker-path".to_string(), engine.display().to_string()];
        for (build, expected_context) in cases {
            let resolved = resolved_config(&root, json!({"build": build}));
            build_base_image(
                &resolved,
                &args,
                "example/context:test",
                BuildStage::Terminal,
            )
            .expect("base image");
            let invocation = fs::read_to_string(&log).expect("engine argv");
            assert_eq!(
                invocation.lines().last(),
                expected_context.to_str(),
                "{build}"
            );
        }
    }

    #[test]
    fn build_image_builds_base_image_with_args_and_pushes_successfully() {
        let root = unique_temp_dir("devcontainer-build-base-success");
        let resolved = resolved_config(
            &root,
            json!({
                "build": {
                    "dockerfile": "Dockerfile",
                    "context": "..",
                    "args": {
                        "STRING_ARG": "value",
                        "IGNORED_ARG": true
                    }
                }
            }),
        );
        fs::write(
            root.join(".devcontainer").join("Dockerfile"),
            "FROM debian:bookworm\n",
        )
        .expect("dockerfile");
        let log = root.join("engine.log");
        let engine = write_engine_script(
            &root,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexit 0\n",
                log.display()
            ),
        );
        let args = vec![
            "--docker-path".to_string(),
            engine.display().to_string(),
            "--image-name".to_string(),
            "example/native:test".to_string(),
            "--push".to_string(),
        ];

        let image = build_image(&resolved, &args).expect("built image");

        assert_eq!(image, "example/native:test");
        let log = fs::read_to_string(log).expect("engine log");
        assert!(log.contains("--build-arg STRING_ARG=value"), "{log}");
        assert!(!log.contains("IGNORED_ARG"), "{log}");
        assert!(log.contains("push example/native:test"), "{log}");
    }

    #[test]
    fn build_base_image_defaults_build_shape_and_accepts_docker_file_alias() {
        let root = unique_temp_dir("devcontainer-build-base-defaults");
        let resolved = resolved_config(
            &root,
            json!({
                "build": {
                    "dockerFile": "Dockerfile.alt"
                }
            }),
        );
        fs::write(
            root.join(".devcontainer").join("Dockerfile.alt"),
            "FROM debian:bookworm\n",
        )
        .expect("dockerfile");
        let log = root.join("engine.log");
        let engine = write_engine_script(
            &root,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexit 0\n",
                log.display()
            ),
        );

        build_base_image(
            &resolved,
            &["--docker-path".to_string(), engine.display().to_string()],
            "example/native:test",
            BuildStage::Terminal,
        )
        .expect("base image");

        let log = fs::read_to_string(log).expect("engine log");
        assert!(log.contains("Dockerfile.alt"), "{log}");
        assert!(
            log.contains(&format!(" {}", root.join(".devcontainer").display())),
            "{log}"
        );
    }

    #[test]
    fn build_base_image_uses_default_build_definition_when_called_without_build_config() {
        let root = unique_temp_dir("devcontainer-build-base-empty-config");
        let resolved = resolved_config(&root, json!({}));
        let log = root.join("engine.log");
        let engine = write_engine_script(
            &root,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexit 0\n",
                log.display()
            ),
        );

        build_base_image(
            &resolved,
            &["--docker-path".to_string(), engine.display().to_string()],
            "example/native:test",
            BuildStage::Terminal,
        )
        .expect("base image");

        let log = fs::read_to_string(log).expect("engine log");
        assert!(log.contains("Dockerfile"), "{log}");
        assert!(
            log.contains(&format!(" {}", root.join(".devcontainer").display())),
            "{log}"
        );
    }

    #[test]
    fn build_image_layers_features_over_image_configs() {
        let root = unique_temp_dir("devcontainer-build-image-feature-success");
        write_local_feature(
            &root,
            "local-feature",
            json!({
                "featureFlag": {
                    "type": "string",
                    "default": "enabled"
                }
            }),
        );
        let resolved = resolved_config(
            &root,
            json!({
                "image": "debian:bookworm",
                "features": {
                    "../local-feature": {}
                }
            }),
        );
        let captured = root.join("feature.Dockerfile");
        let engine = write_engine_script(
            &root,
            &format!(
                r#"#!/bin/sh
set -eu
if [ "$1" = image ]; then
  printf 'developer:1234\nlinux/amd64\n'
  exit 0
fi
dockerfile=
while [ "$#" -gt 0 ]; do
  if [ "$1" = "--file" ]; then
    dockerfile="$2"
    shift 2
    continue
  fi
  shift
done
cp "$dockerfile" '{}'
exit 0
"#,
                captured.display()
            ),
        );
        let args = vec![
            "--docker-path".to_string(),
            engine.display().to_string(),
            "--image-name".to_string(),
            "example/featured:test".to_string(),
        ];

        let image = build_image(&resolved, &args).expect("featured image");

        assert_eq!(image, "example/featured:test");
        let dockerfile = fs::read_to_string(captured).expect("captured dockerfile");
        assert!(
            dockerfile.contains("FROM debian:bookworm\nUSER root\n"),
            "{dockerfile}"
        );
        assert!(
            dockerfile.ends_with(
                "ARG _DEV_CONTAINERS_IMAGE_USER=root\nUSER $_DEV_CONTAINERS_IMAGE_USER\n"
            ),
            "{dockerfile}"
        );
        assert!(
            dockerfile.contains(r#"FEATUREFLAG='"'"'enabled'"'"' ./install.sh"#),
            "{dockerfile}"
        );
    }

    #[test]
    fn build_image_layers_features_over_build_configs() {
        let root = unique_temp_dir("devcontainer-build-feature-success");
        write_local_feature(&root, "local-feature", json!({}));
        let resolved = resolved_config(
            &root,
            json!({
                "build": {
                    "dockerfile": "Dockerfile"
                },
                "features": {
                    "../local-feature": {}
                }
            }),
        );
        fs::write(
            root.join(".devcontainer").join("Dockerfile"),
            "FROM debian:bookworm\n",
        )
        .expect("dockerfile");
        let log = root.join("engine.log");
        let engine = write_engine_script(
            &root,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexit 0\n",
                log.display()
            ),
        );
        let args = vec![
            "--docker-path".to_string(),
            engine.display().to_string(),
            "--image-name".to_string(),
            "example/featured:test".to_string(),
        ];

        let image = build_image(&resolved, &args).expect("featured image");

        assert_eq!(image, "example/featured:test");
        let log = fs::read_to_string(log).expect("engine log");
        assert!(log.contains("--tag example/featured:test-base"), "{log}");
        assert!(log.contains("--tag example/featured:test"), "{log}");
    }

    #[test]
    fn build_feature_image_succeeds_and_cleans_up_empty_feature_contexts() {
        let root = unique_temp_dir("devcontainer-feature-build-success");
        let log = root.join("engine.log");
        let engine = write_engine_script(
            &root,
            &format!(
                r#"#!/bin/sh
set -eu
printf '%s\n' "$*" >> '{}'
if [ "$1" = image ]; then exit 0; fi
last=
for arg in "$@"; do
  last="$arg"
done
test -d "$last"
exit 0
"#,
                log.display()
            ),
        );
        let args = vec!["--docker-path".to_string(), engine.display().to_string()];

        let image = build_feature_image(
            &args,
            "example/native:test",
            "example/base:test",
            &[],
            false,
        )
        .expect("feature build");

        assert_eq!(image, "example/native:test");
        let log = fs::read_to_string(log).expect("engine log");
        assert!(log.contains("--tag example/native:test"), "{log}");
    }

    #[test]
    fn maybe_push_image_is_noop_without_push_flag() {
        maybe_push_image(&[], "example/native:test").expect("push skipped");
    }

    #[test]
    fn maybe_push_image_pushes_when_requested() {
        let root = unique_temp_dir("devcontainer-build-push-success");
        let log = root.join("engine.log");
        let engine = write_engine_script(
            &root,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexit 0\n",
                log.display()
            ),
        );
        let args = vec![
            "--docker-path".to_string(),
            engine.display().to_string(),
            "--push".to_string(),
        ];

        maybe_push_image(&args, "example/native:test").expect("push");

        let log = fs::read_to_string(log).expect("engine log");
        assert!(log.contains("push example/native:test"), "{log}");
    }

    #[test]
    fn build_feature_image_reports_engine_failures() {
        let root = unique_temp_dir("devcontainer-feature-build-failure");
        let engine = write_engine_script(
            &root,
            r#"#!/bin/sh
set -eu
if [ "$1" = "build" ]; then
  echo "feature build rejected" >&2
  exit 24
fi
exit 0
"#,
        );
        let args = vec![
            "--no-cache".to_string(),
            "--docker-path".to_string(),
            engine.display().to_string(),
        ];

        let error = build_feature_image(
            &args,
            "example/native:test",
            "example/base:test",
            &[],
            false,
        )
        .expect_err("feature build failure");

        assert_eq!(error, "feature build rejected");
    }

    #[test]
    fn build_feature_image_reports_engine_spawn_failures() {
        let root = unique_temp_dir("devcontainer-feature-build-spawn-failure");
        fs::create_dir_all(&root).expect("root dir");
        let missing_engine = root.join("missing-engine");
        let args = vec![
            "--docker-path".to_string(),
            missing_engine.display().to_string(),
        ];

        let error = build_feature_image(
            &args,
            "example/native:test",
            "example/base:test",
            &[],
            false,
        )
        .expect_err("feature build spawn failure");

        assert!(error.contains("missing-engine"), "{error}");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn maybe_push_image_reports_engine_failures() {
        let root = unique_temp_dir("devcontainer-build-push-failure");
        let engine = write_engine_script(
            &root,
            r#"#!/bin/sh
set -eu
if [ "$1" = "push" ]; then
  echo "push rejected" >&2
  exit 12
fi
exit 0
"#,
        );
        let args = vec![
            "--docker-path".to_string(),
            engine.display().to_string(),
            "--push".to_string(),
        ];

        let error = maybe_push_image(&args, "example/native:test").expect_err("push failure");

        assert_eq!(error, "push rejected");
    }

    #[test]
    fn maybe_push_image_reports_engine_spawn_failures() {
        let root = unique_temp_dir("devcontainer-build-push-spawn-failure");
        fs::create_dir_all(&root).expect("root dir");
        let missing_engine = root.join("missing-engine");
        let args = vec![
            "--docker-path".to_string(),
            missing_engine.display().to_string(),
            "--push".to_string(),
        ];

        let error = maybe_push_image(&args, "example/native:test").expect_err("push spawn failure");

        assert!(error.contains("missing-engine"), "{error}");
        let _ = fs::remove_dir_all(root);
    }
}
