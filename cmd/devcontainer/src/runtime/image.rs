//! Container image reference helpers.

#![cfg_attr(not(test), allow(dead_code))]

use serde_json::Value;

use super::engine;

pub(super) fn inspect_image_with_missing_config(args: &[String], name: &str) -> Option<Value> {
    let output = engine::run_engine(
        args,
        vec![
            "inspect".into(),
            "--type".into(),
            "image".into(),
            name.into(),
        ],
    )
    .ok()?;
    if output.status_code != 0 {
        return None;
    }
    let mut images: Vec<Value> = serde_json::from_str(&output.stdout).ok()?;
    let image = images.pop()?;
    if !image.is_object() || !image["Config"].is_null() {
        return None;
    }
    eprintln!("The image config of {name} is missing, continuing without the image's user, environment variables and labels.");
    Some(image)
}

fn qualify_image_name(name: &str) -> String {
    let segments = name.split('/').collect::<Vec<_>>();
    match segments.as_slice() {
        [_] => format!("docker.io/library/{name}"),
        ["docker.io", image] => format!("docker.io/library/{image}"),
        [_, _] => format!("docker.io/{name}"),
        _ => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::qualify_image_name;

    #[test]
    fn qualifies_docker_io_shorthands() {
        assert_eq!(qualify_image_name("ubuntu"), "docker.io/library/ubuntu");
        assert_eq!(
            qualify_image_name("docker.io/ubuntu"),
            "docker.io/library/ubuntu"
        );
        assert_eq!(qualify_image_name("random/image"), "docker.io/random/image");
        assert_eq!(qualify_image_name("foo/random/image"), "foo/random/image");
    }
}
