//! macOS backend: Spotlight's MDQuery API (CoreServices), run asynchronously
//! on the calling worker thread's run loop so it can be stopped as soon as the
//! user types again, and capped so broad queries ("a") stay quick.

use super::backend::{Backend, Find, Hit, Match, Request};
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFGetTypeID, CFIndex, CFOptionFlags, CFTypeRef, TCFType};
use core_foundation::date::{CFDate, CFDateGetTypeID};
use core_foundation::number::{CFNumber, CFNumberGetTypeID};
use core_foundation::runloop::{CFRunLoopRunInMode, kCFRunLoopDefaultMode};
use core_foundation::string::{CFString, CFStringGetTypeID, CFStringRef};
use std::ffi::c_void;
use std::time::{Duration, Instant};

type MDQueryRef = *mut c_void;

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn MDQueryCreate(
        allocator: *const c_void,
        query: CFStringRef,
        value_list_attrs: CFArrayRef,
        sorting_attrs: CFArrayRef,
    ) -> MDQueryRef;
    fn MDQuerySetSearchScope(query: MDQueryRef, scope: CFArrayRef, options: u32);
    fn MDQuerySetMaxCount(query: MDQueryRef, size: CFIndex);
    fn MDQueryExecute(query: MDQueryRef, flags: CFOptionFlags) -> u8;
    fn MDQueryStop(query: MDQueryRef);
    fn MDQueryIsGatheringComplete(query: MDQueryRef) -> u8;
    fn MDQueryGetResultCount(query: MDQueryRef) -> CFIndex;
    fn MDQueryGetAttributeValueOfResultAtIndex(
        query: MDQueryRef,
        name: CFStringRef,
        idx: CFIndex,
    ) -> CFTypeRef;
    fn MDQueryDisableUpdates(query: MDQueryRef);
    fn MDQueryEnableUpdates(query: MDQueryRef);
    fn CFRelease(cf: CFTypeRef);
    fn MDQueryGetResultAtIndex(query: MDQueryRef, idx: CFIndex) -> CFTypeRef;
    fn MDItemCopyAttribute(item: CFTypeRef, name: CFStringRef) -> CFTypeRef;
}

/// Seconds between the Unix and Core Foundation epochs.
const CF_EPOCH: f64 = 978_307_200.0;
/// After this, show what's been gathered so far.
const PARTIAL_AFTER: Duration = Duration::from_millis(250);
/// Give up gathering after this and use what's there.
const DEADLINE: Duration = Duration::from_secs(4);

const ATTRS: [&str; 7] = [
    "kMDItemPath",
    "kMDItemFSName",
    "kMDItemContentType",
    "kMDItemKind",
    "kMDItemFSSize",
    "kMDItemContentModificationDate",
    "kMDItemLastUsedDate",
];

pub struct Spotlight;

/// Escape a term for a quoted Spotlight query string (`*` is the wildcard).
fn escape(term: &str) -> String {
    let mut out = String::with_capacity(term.len());
    for c in term.chars() {
        if matches!(c, '\\' | '"' | '*' | '\'') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn short(t: &str) -> bool {
    t.chars().count() <= 2
}

/// The Spotlight query string for a request.
pub fn predicate(find: &Find) -> String {
    match find {
        Find::Name {
            terms,
            how,
            used_within_days,
        } => {
            let mut p = match how {
                Match::Exact => {
                    let q = escape(&terms.join(" "));
                    format!("(kMDItemFSName == \"{q}\"cd || kMDItemFSName == \"{q}.*\"cd)")
                }
                Match::WordPrefix | Match::Contains => terms
                    .iter()
                    .map(|t| {
                        if *how == Match::WordPrefix || short(t) {
                            format!("kMDItemFSName == \"{}*\"cdw", escape(t))
                        } else {
                            format!("kMDItemFSName == \"*{}*\"cd", escape(t))
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" && "),
            };
            if let Some(d) = used_within_days {
                p.push_str(&format!(" && kMDItemLastUsedDate >= $time.today(-{d})"));
            }
            p
        }
        Find::Recent { days } => format!(
            "kMDItemLastUsedDate >= $time.today(-{days}) && kMDItemContentType != \"com.apple.application-bundle\""
        ),
    }
}

struct Query(MDQueryRef);

impl Drop for Query {
    fn drop(&mut self) {
        unsafe {
            MDQueryStop(self.0);
            CFRelease(self.0 as CFTypeRef);
        }
    }
}

fn string(v: CFTypeRef) -> Option<String> {
    if v.is_null() || unsafe { CFGetTypeID(v) } != unsafe { CFStringGetTypeID() } {
        return None;
    }
    Some(unsafe { CFString::wrap_under_get_rule(v as CFStringRef) }.to_string())
}

fn date(v: CFTypeRef) -> Option<i64> {
    if v.is_null() || unsafe { CFGetTypeID(v) } != unsafe { CFDateGetTypeID() } {
        return None;
    }
    let d = unsafe { CFDate::wrap_under_get_rule(v as _) };
    Some((d.abs_time() + CF_EPOCH) as i64)
}

fn number(v: CFTypeRef) -> Option<u64> {
    if v.is_null() || unsafe { CFGetTypeID(v) } != unsafe { CFNumberGetTypeID() } {
        return None;
    }
    let n = unsafe { CFNumber::wrap_under_get_rule(v as _) };
    n.to_i64().map(|n| n.max(0) as u64)
}

impl Query {
    fn snapshot(&self, names: &[CFString]) -> Vec<Hit> {
        unsafe {
            MDQueryDisableUpdates(self.0);
        }
        let n = unsafe { MDQueryGetResultCount(self.0) };
        let mut out = Vec::with_capacity(n.max(0) as usize);
        for i in 0..n {
            let get = |a: usize| unsafe {
                MDQueryGetAttributeValueOfResultAtIndex(self.0, names[a].as_concrete_TypeRef(), i)
            };
            // kMDItemPath isn't served from the value list; ask the item.
            let Some(path) = (unsafe {
                let item = MDQueryGetResultAtIndex(self.0, i);
                if item.is_null() {
                    None
                } else {
                    let v = MDItemCopyAttribute(item, names[0].as_concrete_TypeRef());
                    let s = string(v);
                    if !v.is_null() {
                        CFRelease(v);
                    }
                    s
                }
            }) else {
                continue;
            };
            let name = string(get(1))
                .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(&path).to_owned());
            let content_type = string(get(2));
            let is_dir = matches!(
                content_type.as_deref(),
                Some("public.folder" | "public.volume" | "com.apple.mount-point")
            );
            out.push(Hit {
                path,
                name,
                is_dir,
                content_type,
                kind: string(get(3)),
                size: number(get(4)),
                modified: date(get(5)),
                last_used: date(get(6)),
            });
        }
        unsafe {
            MDQueryEnableUpdates(self.0);
        }
        out
    }
}

impl Backend for Spotlight {
    fn search(
        &self,
        req: &Request,
        cancelled: &dyn Fn() -> bool,
        partial: &mut dyn FnMut(Vec<Hit>),
    ) -> Result<Vec<Hit>, String> {
        if req.scopes.is_empty() {
            return Ok(Vec::new());
        }
        let started = Instant::now();
        let text = CFString::new(&predicate(&req.find));
        let names: Vec<CFString> = ATTRS.iter().map(|a| CFString::new(a)).collect();
        let attrs = CFArray::from_CFTypes(&names);
        let raw = unsafe {
            MDQueryCreate(
                std::ptr::null(),
                text.as_concrete_TypeRef(),
                attrs.as_concrete_TypeRef(),
                std::ptr::null(),
            )
        };
        if raw.is_null() {
            return Err("Spotlight rejected the query".into());
        }
        let q = Query(raw);
        let paths: Vec<CFString> = req
            .scopes
            .iter()
            .map(|p| CFString::new(&p.to_string_lossy()))
            .collect();
        let scope = CFArray::from_CFTypes(&paths);
        unsafe {
            MDQuerySetSearchScope(q.0, scope.as_concrete_TypeRef(), 0);
            MDQuerySetMaxCount(q.0, req.cap as CFIndex);
            if MDQueryExecute(q.0, 0) == 0 {
                return Err("Spotlight couldn't run the query (is indexing turned off?)".into());
            }
        }
        let mut sent_partial = false;
        loop {
            let r = unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.02, 0) };
            if cancelled() {
                return Ok(Vec::new());
            }
            if unsafe { MDQueryIsGatheringComplete(q.0) } != 0 {
                break;
            }
            let count = unsafe { MDQueryGetResultCount(q.0) };
            if count as usize >= req.cap || started.elapsed() > DEADLINE {
                break;
            }
            if !sent_partial && started.elapsed() > PARTIAL_AFTER && count > 0 {
                sent_partial = true;
                partial(q.snapshot(&names));
            }
            // kCFRunLoopRunFinished: no sources yet; don't spin.
            if r == 1 {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        let hits = q.snapshot(&names);
        log::debug!(
            "files: spotlight {} hits in {:?}",
            hits.len(),
            started.elapsed()
        );
        Ok(hits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(terms: &[&str], how: Match, used: Option<u32>) -> Find {
        Find::Name {
            terms: terms.iter().map(|t| t.to_string()).collect(),
            how,
            used_within_days: used,
        }
    }

    #[test]
    fn predicates_escape_and_limit_short_terms() {
        assert_eq!(
            predicate(&name(&["inv", "a"], Match::Contains, None)),
            "kMDItemFSName == \"*inv*\"cd && kMDItemFSName == \"a*\"cdw"
        );
        assert_eq!(
            predicate(&name(&["inv"], Match::WordPrefix, Some(90))),
            "kMDItemFSName == \"inv*\"cdw && kMDItemLastUsedDate >= $time.today(-90)"
        );
        assert_eq!(
            predicate(&name(&["my", "notes"], Match::Exact, None)),
            "(kMDItemFSName == \"my notes\"cd || kMDItemFSName == \"my notes.*\"cd)"
        );
        assert_eq!(
            predicate(&name(&["say \"hi\"*"], Match::Contains, None)),
            "kMDItemFSName == \"*say \\\"hi\\\"\\**\"cd"
        );
        assert!(predicate(&Find::Recent { days: 14 }).contains("$time.today(-14)"));
    }

    /// Runs a real Spotlight query: `cargo test spotlight_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn spotlight_live() {
        let home = super::super::backend::home();
        for (find, cap) in [
            (name(&["headlamp"], Match::Exact, None), 200),
            (name(&["headlamp"], Match::WordPrefix, Some(365)), 1000),
            (name(&["headlamp"], Match::Contains, None), 3000),
            (name(&["a"], Match::Contains, None), 3000),
            (Find::Recent { days: 14 }, 2000),
        ] {
            let t = Instant::now();
            let req = Request {
                find: find.clone(),
                scopes: vec![home.clone()],
                cap,
            };
            let hits = Spotlight
                .search(&req, &|| false, &mut |p| {
                    eprintln!("  partial: {}", p.len())
                })
                .unwrap();
            eprintln!("{find:?}: {} hits in {:?}", hits.len(), t.elapsed());
            if let Some(h) = hits.first() {
                eprintln!("  e.g. {:?} kind={:?} size={:?}", h.name, h.kind, h.size);
            }
        }
    }
}
