//! The camera, as PipeWire's graph says it: the output of `pw-dump -m`, which writes the graph
//! once, whole, and then each object that is made or changes, whole, and `{"id": N, "info": null}`
//! for each that goes. PipeWire lists a camera as a node of the class `Video/Source` that its
//! session manager marks as one (`media.role = Camera`, and the `device.api` of the camera's
//! driver), and a program that wants its pictures as a node of the class `Stream/Input/Video` that
//! a link joins to it; the link is `active` while the pictures flow. The mark matters: other
//! sources of video are of the class `Video/Source` too, and a screen cast must not read as a
//! camera. That is all the Widget knows of the camera: a program that opens `/dev/video*` itself
//! never makes such a node.

use std::collections::BTreeMap;

use serde_json::Value;

use super::{Kind, Who};
use crate::volume::{FALLBACK_ICON, Stream, who};

/// The class PipeWire gives the node of a camera, and of other sources of video.
const SOURCE: &str = "Video/Source";
/// The class of the node of a program that receives video.
const RECEIVER: &str = "Stream/Input/Video";
/// The `media.role` of the node of a camera.
const CAMERA_ROLE: &str = "Camera";
/// The `device.api` of the drivers that make a node a camera.
const CAMERA_APIS: [&str; 2] = ["v4l2", "libcamera"];
/// The most text of one array of the output kept before it is let go as no array: the whole graph
/// of a busy session is a few hundred kilobytes.
const MAX_ARRAY: usize = 16 << 20;

/// The objects of PipeWire's graph that matter here, by their number.
#[derive(Debug, Default)]
pub struct Graph {
    objects: BTreeMap<u32, Object>,
}

#[derive(Debug)]
enum Object {
    Node {
        class: String,
        /// Whether it is the node of a camera: a source of video its driver or its session
        /// manager says is one.
        camera: bool,
        /// The program that made it, whose own name stands in for the node's when it names none.
        client: Option<u32>,
        name: Option<String>,
        media_name: Option<String>,
        icon: Option<String>,
    },
    Link {
        from: u32,
        to: u32,
        active: bool,
    },
    /// A program connected to PipeWire, by the name it gave.
    Client {
        name: Option<String>,
    },
}

impl Graph {
    /// Takes in one array of the output of `pw-dump`: a new or changed object replaces the one of
    /// its number (the number of an object that went can be given to another of another kind),
    /// and an object with no `info` is gone. What is not shaped so, and what is not a node, a
    /// link or a client, is let go.
    pub fn apply(&mut self, update: &Value) {
        let Some(list) = update.as_array() else {
            return;
        };
        for object in list {
            let Some(id) = (object.get("id").and_then(Value::as_u64)).and_then(|id| u32::try_from(id).ok())
            else {
                continue;
            };
            let kept = match (object.get("type").and_then(Value::as_str), object.get("info")) {
                (_, None | Some(Value::Null)) => None,
                (Some("PipeWire:Interface:Node"), Some(info)) => Some(node(info)),
                (Some("PipeWire:Interface:Link"), Some(info)) => link(info),
                (Some("PipeWire:Interface:Client"), Some(info)) => Some(Object::Client {
                    name: text(info, "application.name"),
                }),
                _ => None,
            };
            match kept {
                Some(kept) => self.objects.insert(id, kept),
                None => self.objects.remove(&id),
            };
        }
    }

    /// The programs that receive pictures of a camera right now, once each: the receiver at the
    /// end of each active link that starts at a camera.
    pub fn cameras(&self) -> Vec<Who> {
        let mut using = Vec::new();
        for object in self.objects.values() {
            let Object::Link {
                from,
                to,
                active: true,
            } = object
            else {
                continue;
            };
            let is_camera = matches!(self.objects.get(from), Some(Object::Node { camera: true, .. }));
            let Some(Object::Node {
                class,
                client,
                name,
                media_name,
                icon,
                ..
            }) = self.objects.get(to)
            else {
                continue;
            };
            if !is_camera || class != RECEIVER {
                continue;
            }
            // a node that names no program is named for the one that made it
            let made_by = match self.objects.get(&client.unwrap_or(u32::MAX)) {
                Some(Object::Client { name }) => name.as_deref(),
                _ => None,
            };
            let (name, icon) = who(Stream {
                name: name.as_deref().or(made_by),
                media_name: media_name.as_deref(),
                icon_name: icon.as_deref(),
                ..Stream::default()
            });
            // a program on a camera that names no icon has the camera's, not the sound's
            let icon = match icon == FALLBACK_ICON {
                true => Kind::Camera.fallback_icon().to_owned(),
                false => icon,
            };
            let program = Who { name, icon };
            if !using.contains(&program) {
                using.push(program);
            }
        }
        using
    }
}

fn text(info: &Value, key: &str) -> Option<String> {
    (info.get("props")?.get(key)?.as_str()).map(str::to_owned)
}

fn node(info: &Value) -> Object {
    let class = text(info, "media.class").unwrap_or_default();
    let camera = class == SOURCE
        && (text(info, "media.role").as_deref() == Some(CAMERA_ROLE)
            || text(info, "device.api").is_some_and(|api| CAMERA_APIS.contains(&api.as_str())));
    Object::Node {
        camera,
        client: info
            .get("props")
            .and_then(|props| props.get("client.id")?.as_u64())
            .and_then(|id| id.try_into().ok()),
        class,
        name: text(info, "application.name"),
        media_name: text(info, "media.name"),
        // a program of PipeWire's own writes the icon's key with a hyphen, the PulseAudio
        // protocol's has an underscore
        icon: text(info, "application.icon_name").or_else(|| text(info, "application.icon-name")),
    }
}

fn link(info: &Value) -> Option<Object> {
    let end = |key: &str| info.get(key)?.as_u64()?.try_into().ok();
    Some(Object::Link {
        from: end("output-node-id")?,
        to: end("input-node-id")?,
        active: info.get("state").and_then(Value::as_str) == Some("active"),
    })
}

/// The arrays of `pw-dump`'s output, cut from its lines: each begins with a line that is `[` and
/// ends with one that is `]`, with nothing before it on the line (what is inside is indented), and
/// is written whole.
#[derive(Debug, Default)]
pub struct Arrays {
    /// The lines of the array in the making; `None` between arrays.
    lines: Option<String>,
}

impl Arrays {
    /// Takes in one line of the output (without its newline); the array it ends, if it ends
    /// one. A line outside an array, and an array that is not JSON, are let go.
    pub fn line(&mut self, line: &str) -> Option<Value> {
        match (line, self.lines.as_mut()) {
            ("[", _) => {
                self.lines = Some(String::from("[\n"));
                None
            }
            ("]", Some(lines)) => {
                lines.push(']');
                serde_json::from_str(&self.lines.take()?).ok()
            }
            (_, Some(lines)) if lines.len() + line.len() > MAX_ARRAY => {
                self.lines = None;
                None
            }
            (_, Some(lines)) => {
                lines.push_str(line);
                lines.push('\n');
                None
            }
            (_, None) => None,
        }
    }
}
