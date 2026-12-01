mod go;
mod node;
mod python;
mod ruby;
mod rust;
mod clojure;
use crate::types::{
    BuildOutput,
    BuildStatus,
};
use colored::Colorize;
use compiler::{
    Arch,
    Lang,
    LangRuntime,
};
use composer::Build;
use configurator as c;
use kit as u;
use kit::sh;
use provider::{
    Auth,
    aws,
    aws::s3,
};

fn gen_dockerfile(dir: &str, arch: &Arch, langr: &LangRuntime, skip_dev_deps: bool, bs: &Build) {
    let Build { pre, post, .. } = bs;
    match langr.to_lang() {
        Lang::Python => python::gen_dockerfile(dir, langr, bs),
        Lang::Ruby => {
            if skip_dev_deps {
                ruby::gen_dockerfile(dir, langr, pre, post);
            } else {
                ruby::gen_dockerfile_no_wrap(dir, langr, pre, post);
            }
        }
        Lang::Rust => rust::gen_dockerfile(dir),
        Lang::Go => go::gen_dockerfile(dir, arch, pre),
        Lang::Node => node::gen_dockerfile(dir),
        Lang::Clojure => clojure::gen_dockerfile(dir, pre),
    }
}

fn gen_dockerfile_unshared(dir: &str, arch: &Arch, langr: &LangRuntime, _wrap: bool, bs: &Build) {
    let Build { pre, post, .. } = bs;

    match langr.to_lang() {
        Lang::Python => python::gen_dockerfile_unshared(dir, langr, bs),
        Lang::Ruby => ruby::gen_dockerfile_unshared(dir, langr, pre, post),
        Lang::Rust => rust::gen_dockerfile(dir),
        Lang::Go => go::gen_dockerfile(dir, arch, pre),
        Lang::Node => node::gen_dockerfile(dir),
        Lang::Clojure => clojure::gen_dockerfile(dir, pre),
    }
}

fn gen_dockerignore(dir: &str) -> bool {
    crate::gen_dockerignore(dir)
}

async fn get_token(auth: &Auth) -> String {
    match c::getenv("CODEARTIFACT_AUTH_TOKEN") {
        Ok(t) => t,
        Err(_) => {
            let client = aws::codeartifact::make_client(auth).await;
            aws::codeartifact::get_auth_token(&client, &auth.name, &auth.account).await
        }
    }
}

fn _create_buildx_container(name: &str, dir: &str, arch: &Arch) -> String {
    let container_sha = format!("{}_{}", name, u::checksum_str(dir));

    let platform = as_platform(arch);
    let create_cont_str = format!(
        "docker buildx create --platform {platform} --name {container_sha} --use --bootstrap"
    );
    let (status, out, err) = u::runc(&create_cont_str, dir);
    if !status {
        println!("Build failed: {} {}", out, err);
        sh("rm -f Dockerfile wrapper", dir);
        panic!("Build failed. Can't create container");
    }
    container_sha
}

async fn build_with_docker(
    auth: &Auth,
    dir: &str,
    langr: &LangRuntime,
    name: &str,
    shared_context: bool,
    arch: &Arch
) -> (bool, String, String) {
    let root = &u::root();
    let token = match langr.to_lang() {
        Lang::Node => get_token(auth).await,
        _ => String::from(""),
    };
    //let container_sha = create_buildx_container(name, dir);

    let key_file = format!("/tmp/{}-key.txt", name);
    let secret_file = format!("/tmp/{}-secret.txt", name);
    let session_file = format!("/tmp/{}-session.txt", name);

    let cmd_str = if shared_context {
        let (key, secret, aws_token) = auth.get_keys().await;

        u::write_str(&key_file, &key);
        u::write_str(&secret_file, &secret);
        u::write_str(&session_file, &aws_token);

        let out = format!(
            "docker buildx build --platform={} --ssh default --provenance=false --load -t {} --secret id=aws-key,src={} --secret id=aws-secret,src={} --secret id=aws-session,src={} --build-arg AUTH_TOKEN={} --build-context shared={root} .",
            as_platform(arch),
            u::basedir(dir),
            &key_file,
            &secret_file,
            &session_file,
            &token
        );
        out
    } else {
        format!(
            "docker buildx build --platform={} --load -t {} .",
            as_platform(arch),
            u::basedir(dir)
        )
    };

    let (status, out, err) = u::runc(&cmd_str, dir);

    sh(&format!("rm -f {}", &key_file), dir);
    sh(&format!("rm -f {}", &secret_file), dir);
    sh(&format!("rm -f {}", &session_file), dir);

    if !status {
        println!("Build failed: {} {}", out, err);
        sh("rm -f Dockerfile wrapper", dir);
        panic!("Build failed");
    }
    (status, out, err)
}


fn as_platform(arch: &Arch) -> String {
    match arch {
        Arch::Arm64 => String::from("linux/arm64"),
        Arch::X8664 => String::from("linux/amd64"),
    }
}

async fn build_with_docker_noauth(
    dir: &str,
    arch: &Arch
) -> (bool, String, String) {
    let root = &u::root();
    let cmd_str =
        format!(
            "docker buildx build --platform={} --load -t {} --build-context shared={root} .",
            as_platform(arch),
            u::basedir(dir)
        );

    let (status, out, err) = u::runc(&cmd_str, dir);

    if !status {
        println!("Build failed: {} {}", out, err);
        sh("rm -f Dockerfile wrapper", dir);
        panic!("Build failed");
    }
    (status, out, err)
}

fn copy_from_docker(dir: &str, langr: &LangRuntime) {
    let temp_cont = &format!("tmp-{}-{}", u::basedir(dir), u::randstr_n(4));
    let clean = &format!("docker rm -f {}", &temp_cont);

    let run = format!("docker run -d --name {} {}", &temp_cont, u::basedir(dir));
    sh(&clean, dir);
    let (status, out, err) = u::runc(&run, dir);
    if !status {
        println!("Build failed: {} {}", out, err);
        sh("rm -f Dockerfile wrapper", dir);
        panic!("docker run failed");
    }

    let id = sh(&format!("docker ps -aqf \"name={}\"", temp_cont), dir);
    if id.is_empty() {
        sh("rm -f Dockerfile wrapper", dir);
        panic!("Getting docker container id failed");
    }

    tracing::debug!("Container id: {}", &id);

    let (status, out, err) = match langr.to_lang() {
        Lang::Rust => {
            u::runc(
                &format!(
                    "docker cp {}:/build/target/lambda/bootstrap/bootstrap bootstrap",
                    id
                ),
                dir,
            )
        },
        Lang::Clojure => {
            u::runc(&format!("docker cp {}:/build/lambda.jar lambda.zip", id), dir)
        }
        Lang::Go => {
            u::runc(&format!("docker cp {}:/build/bootstrap bootstrap", id), dir)
        }
        _ => {
            u::runc(&format!("docker cp {}:/build build", id), dir)
        }
    };
    if !status {
        println!("Build failed: {} {}", out, err);
        sh("rm -f Dockerfile wrapper", dir);
        panic!("docker cp failed");
    }
    sh(&clean, dir);
    sh("rm -f Dockerfile wrapper", dir);
}

fn zip(dir: &str, langr: &LangRuntime) {
    let ver = match langr {
        LangRuntime::Ruby32 => "3.2.0",
        LangRuntime::Ruby34 => "3.4.0",
        _ => ""
    };
    let (status, out, err) = match langr.to_lang() {
        Lang::Python => {
            if !u::path_exists(dir, "build/python") {
                println!(
                    "{} Inline build produced no dependencies for {} `build/python` missing.\n\
                    Add a dependency file for your respective `package_manager` choice\n\
                    OR use `kind: Code` for a no dependency build",
                    "[Error]".red(),
                    dir
                );
                std::process::exit(1);
            }
            let cmd = "rm -rf build && zip -q -9 -r ../../lambda.zip .";
            u::runc(&cmd, &format!("{}/build/python", dir))
        }
        Lang::Ruby => {
            let cmd = format!("cd build/ruby && find . -type d -name \".git\" | xargs rm -rf && rm -rf gems/{}/cache/bundler/git && sed -i \"/group/,/end:/d\" Gemfile && zip -q -9 --exclude=\"**/.git/**\" -r ../../lambda.zip . && cd -", ver);
            u::runc(&cmd, dir)
        }
        Lang::Node => {
            let cmd = "cd build && zip -q -9 -r ../lambda.zip node_modules && cd -";
            u::runc(&cmd, dir)
        }
        Lang::Rust => {
            let command = "zip -q -r lambda.zip bootstrap";
            u::runc(command, dir)
        }
        Lang::Go => {
            let command = "zip -q -r lambda.zip bootstrap";
            u::runc(command, dir)
        }
        Lang::Clojure => (true, String::from(""), String::from("")),
    };
    if !status {
        println!("zip fail: {} {} {}", status, out, err);
        panic!("Build failed");
    }

}

async fn should_build_deps(auth: &Auth, uri: &str, _use_asset_store: bool) -> bool {
    match c::getenv("TC_SKIP_BUILD") {
        Ok(_) => false,
        Err(_) => match c::getenv("TC_USE_ASSET_STORE") {
            Ok(_) => {
                if uri.is_empty() {
                    return true;
                }
                let (bucket, key) = s3::parts_of(uri);
                let client = s3::make_client(auth).await;
                let maybe_size = s3::get_object_size(&client, &bucket, &key).await;
                match c::getenv("TC_FORCE_PUBLISH") {
                    Ok(_) => true,
                    Err(_) => match maybe_size {
                        Some(_size) => false,
                        None => true,
                    },
                }
            }
            Err(_) => true,
        },
    }
}

pub async fn build(
    auth: &Auth,
    dir: &str,
    name: &str,
    langr: &LangRuntime,
    arch: &Arch,
    uri: &str,
    bs: &Build,
    use_asset_store: bool,
) -> BuildStatus {
    let Build {
        command,
        shared_context,
        skip_dev_deps,
        ..
    } = bs;

    if should_build_deps(auth, uri, use_asset_store).await {
        sh("rm -rf lambda.zip deps.zip build", &dir);

        let bar = u::progress(8);

        let prefix = format!("Building {} ({}/inline)", name.blue(), langr.to_str());
        bar.set_prefix(prefix);

        if *shared_context {
            gen_dockerfile(dir, arch, langr, *skip_dev_deps, bs)
        } else {
            gen_dockerfile_unshared(dir, arch, langr, *skip_dev_deps, bs);
        }
        bar.inc(1);
        let created_root_dockerignore = gen_dockerignore(dir);
        bar.inc(2);

        let (status, out, err) = build_with_docker(auth, dir, langr, name, *shared_context, arch).await;
        bar.inc(3);

        if !status {
            println!("Inline build failed {}", name);
            println!("Err {}, {}", out, err);
            std::process::exit(1);
        }

        copy_from_docker(dir, langr);
        bar.inc(4);
        sh("rm -f Dockerfile wrapper .dockerignore", dir);
        if created_root_dockerignore {
            crate::cleanup_root_dockerignore(dir);
        }
        bar.inc(5);

        sh(command, dir);
        bar.inc(6);

        zip(dir, langr);
        bar.inc(7);
        match c::getenv("TC_INSPECT_BUILD") {
            Ok(_) => (),
            Err(_) => {
                sh("rm -rf build build.json deps.edn build.clj lambda.clj", dir);
            }
        }

        bar.inc(8);
        bar.finish();

        BuildStatus {
            path: format!("{}/lambda.zip", dir),
            status: status,
            out: out,
            err: err,
        }
    } else {
        println!("Skipping Inline build ({})", name.green());
        sh(command, dir);
        BuildStatus {
            path: format!("{}/lambda.zip", dir),
            status: true,
            out: String::from(""),
            err: String::from(""),
        }
    }
}

pub async fn build_noauth(
    dir: &str,
    name: &str,
    langr: &LangRuntime,
    arch: &Arch,
    bs: &Build,
) -> BuildStatus {
    let Build {
        command,
        shared_context,
        skip_dev_deps,
        ..
    } = bs;

    sh("rm -rf lambda.zip deps.zip build", &dir);

    let bar = u::progress(8);

    let prefix = format!("Building {} ({}/inline)", name.blue(), langr.to_str());
    bar.set_prefix(prefix);

    if *shared_context {
        gen_dockerfile(dir, arch, langr, *skip_dev_deps, bs)
    } else {
        gen_dockerfile_unshared(dir, arch, langr, *skip_dev_deps, bs);
    }
    bar.inc(1);
    let created_root_dockerignore = gen_dockerignore(dir);
    bar.inc(2);

    let (status, out, err) = build_with_docker_noauth(dir, arch).await;
    bar.inc(3);

    if !status {
        println!("Inline build failed {}", name);
        println!("Err {}, {}", out, err);
        std::process::exit(1);
    }

    copy_from_docker(dir, langr);
    bar.inc(4);
    sh("rm -f Dockerfile wrapper .dockerignore", dir);
    if created_root_dockerignore {
        crate::cleanup_root_dockerignore(dir);
    }
    bar.inc(5);

    sh(command, dir);
    bar.inc(6);

    zip(dir, langr);
    bar.inc(7);
    match c::getenv("TC_INSPECT_BUILD") {
        Ok(_) => (),
        Err(_) => {
            sh("rm -rf build build.json deps.edn build.clj lambda.clj", dir);
        }
    }

    bar.inc(8);
    bar.finish();

    BuildStatus {
        path: format!("{}/lambda.zip", dir),
        status: status,
        out: out,
        err: err,
    }
}

pub async fn publish(auth: &Auth, build: &BuildOutput) {
    let (bucket, key) = s3::parts_of(&build.uri);
    let client = s3::make_client(auth).await;
    let maybe_size = s3::get_object_size(&client, &bucket, &key).await;
    let should_publish = match c::getenv("TC_FORCE_PUBLISH") {
        Ok(_) => true,
        Err(_) => match maybe_size {
            Some(_size) => false,
            None => true,
        },
    };

    if should_publish {
        println!("Publishing {}", &key);
        let zip_path = build.artifact.clone();
        s3::upload_file(&client, &bucket, &zip_path, &key).await;
    }
}
