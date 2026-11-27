//! RM-3: `worlds.*` (plan section 3) and `agent.put_lang_jar` (section 5): the worlds of a server folder, and the user's own `client.jar` for
//! English console text.
//!
//! `worlds.delete` / `worlds.copy` are refused with `running` while the server runs (a running server writes its world) and with `busy` during
//! a backup or another world task of the server.

use crate::backup::{busy, level_name, try_task_lock};
use crate::fs_api::{answer, check_space, map_io, slot, str_arg, u64_arg, Inbox};
use crate::ops::{Ctx, Table};
use crate::state::hex;
use crate::supervisor::{Status, SupErr};
use mc_host::{profiles, worlds};
use mc_remote::{Inbound, Request};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::Write;

/// The size limit of the uploaded `client.jar` (the real one is about 10 MB).
pub const LANG_JAR_MAX: u64 = 64 * 1024 * 1024;

pub fn register(t: &mut Table) {
    t.cap("worlds");
    t.op("worlds.list", worlds_list);
    t.op("worlds.delete", worlds_delete);
    t.op("worlds.copy", worlds_copy);
    t.op("agent.put_lang_jar", put_lang_jar);
}

fn server_arg<'a>(ctx: &Ctx, args: &'a Value) -> Result<&'a str, SupErr> {
    let server = str_arg(args, "server")?;
    profiles::valid_name(server).map_err(|m| SupErr::new("bad_path", m))?;
    ctx.sup.server(server)?;
    Ok(server)
}

fn is_running(ctx: &Ctx, server: &str) -> bool {
    ctx.sup.server(server).is_ok_and(|s| matches!(s.status(), Status::Starting | Status::Running | Status::Stopping))
}

fn worlds_list(ctx: &Ctx, req: Request) {
    let r = (|| {
        let server = server_arg(ctx, &req.args)?;
        let dir = ctx.paths.server_dir(server);
        let list: Vec<Value> = worlds::list(&dir).into_iter().map(|w| json!({"name": w.name, "size": w.size, "files": w.files, "dims": w.dims})).collect();
        Ok(json!({"worlds": list, "level_name": level_name(&ctx.paths, server)}))
    })();
    answer(req, r);
}

fn world_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, SupErr> {
    let w = str_arg(args, key)?;
    profiles::valid_world_folder(w).map_err(|m| SupErr::new("bad_path", m))?;
    Ok(w)
}

fn worlds_delete(ctx: &Ctx, req: Request) {
    let r = (|| {
        let server = server_arg(ctx, &req.args)?;
        let world = world_arg(&req.args, "world")?;
        if is_running(ctx, server) {
            return Err(SupErr::new("running", "stop the server first"));
        }
        let _g = try_task_lock(&ctx.paths, server).ok_or_else(busy)?;
        let dir = ctx.paths.server_dir(server);
        if !profiles::has_level(&dir.join(world)) {
            return Err(SupErr::new("not_found", format!("'{world}' is not a world")));
        }
        worlds::delete(&dir, world).map_err(|m| SupErr::new("io", m))?;
        Ok(json!({}))
    })();
    answer(req, r);
}

fn worlds_copy(ctx: &Ctx, req: Request) {
    let r = (|| {
        let server = server_arg(ctx, &req.args)?;
        let world = world_arg(&req.args, "world")?;
        let new_name = world_arg(&req.args, "new_name")?;
        if is_running(ctx, server) {
            return Err(SupErr::new("running", "stop the server first"));
        }
        let _g = try_task_lock(&ctx.paths, server).ok_or_else(busy)?;
        let dir = ctx.paths.server_dir(server);
        if !profiles::has_level(&dir.join(world)) {
            return Err(SupErr::new("not_found", format!("'{world}' is not a world")));
        }
        if dir.join(new_name).exists() {
            return Err(SupErr::new("exists", format!("'{new_name}' exists already")));
        }
        let (_files, bytes) = worlds::tree_size(&dir.join(world));
        check_space(&dir, bytes)?;
        worlds::duplicate(&dir, world, new_name).map_err(|m| SupErr::new("io", m))?;
        Ok(json!({}))
    })();
    answer(req, r);
}

/// `agent.put_lang_jar {size, sha256}`: like `fs.write` into `state/lang/client.jar` (written under `.mcpart`, checked, renamed).
fn put_lang_jar(ctx: &Ctx, req: Request) {
    let r = put_impl(ctx, &req);
    answer(req, r);
}

fn put_impl(ctx: &Ctx, req: &Request) -> Result<Value, SupErr> {
    let _slot = slot(&req.conn)?;
    let size = u64_arg(&req.args, "size")?;
    if size > LANG_JAR_MAX {
        return Err(SupErr::new("too_large", "client.jar is larger than 64 MiB"));
    }
    let expect = str_arg(&req.args, "sha256")?.to_ascii_lowercase();
    let dest = ctx.paths.lang_jar();
    let dir = dest.parent().ok_or_else(|| SupErr::new("io", "bad lang path"))?;
    std::fs::create_dir_all(dir).map_err(|e| map_io(&e))?;
    check_space(dir, size)?;
    let part = dest.with_extension("jar.mcpart");
    let mut f = std::fs::File::create(&part).map_err(|e| map_io(&e))?;
    req.stream.res_more(json!({"resume_from": 0})).map_err(|e| SupErr::new("io", e.to_string()))?;
    let mut hasher = Sha256::new();
    let mut inbox = Inbox::new(&req.stream);
    let r = (|| -> Result<Value, SupErr> {
        let mut got = 0u64;
        let mut head = [0u8; 4];
        loop {
            match inbox.next()? {
                Inbound::Data(d) => {
                    if got == 0 {
                        let n = d.len().min(4);
                        head[..n].copy_from_slice(&d[..n]);
                    }
                    got += d.len() as u64;
                    if got > size {
                        return Err(SupErr::new("io", "more data than announced"));
                    }
                    hasher.update(&d);
                    f.write_all(&d).map_err(|e| map_io(&e))?;
                }
                Inbound::End(_) => break,
                _ => {}
            }
        }
        let sha = hex(&hasher.finalize());
        if got != size || sha != expect {
            return Err(SupErr::new("io", "the upload does not match its size / checksum"));
        }
        if &head != b"PK\x03\x04" {
            return Err(SupErr::new("bad_args", "that is not a jar (zip) file"));
        }
        f.sync_all().map_err(|e| map_io(&e))?;
        drop(f);
        std::fs::rename(&part, &dest).map_err(|e| map_io(&e))?;
        Ok(json!({"size": size}))
    })();
    // a failed upload leaves no part behind (a jar is small: no resume)
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r.map_err(|e| inbox.fail(e))
}
