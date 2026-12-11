//! The iPhone's half of signing in, and of opening a link.
//!
//! Signing in is the system's sheet, `ASWebAuthenticationSession`: a
//! Safari-backed sheet that opens the issuer, shares Safari's cookies, and
//! calls back with the redirect once the issuer sends the browser to the
//! app's scheme. The scheme is the bundle id (`app.fasttrackstudio.task`),
//! declared in `Dioxus.toml`'s `[ios.plist]`, and the issuer has
//! `app.fasttrackstudio.task://auth/callback` registered for the client
//! `task` (as old Task's iOS app used it). A loopback port is no use here:
//! the app is suspended while the sheet is up.
//!
//! The sheet's code is old Task's `apps/mobile/src/ios_auth.rs`, as it was
//! (it built for the phone and the simulator), with the callback handed to
//! Task's `sign-in` rules instead of old Task's.

use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
// `AnyThread` for allocating the session, `MainThreadOnly` for the context
// provider class the protocol makes main-thread-only.
use objc2::{AnyThread as _, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_authentication_services::{ASPresentationAnchor, ASWebAuthenticationPresentationContextProviding, ASWebAuthenticationSession};
use objc2_foundation::{NSDictionary, NSError, NSObject, NSObjectProtocol, NSString, NSURL};
use objc2_ui_kit::UIApplication;
use sign_in::{Attempt, Issuer, authorize_url, parse_callback};

use super::Browser;

/// The URL scheme the callback arrives on: the bundle id.
const SCHEME: &str = "app.fasttrackstudio.task";

/// The client the issuer registered the scheme's redirect for.
const CLIENT: &str = "task";

define_class!(
    /// Tells the session which window to present its sheet over. Required on
    /// iOS 13+; without it `start` fails with "presentation context invalid".
    #[unsafe(super(NSObject))]
    // The protocol is main-thread-only (it hands out UI), so the class
    // conforming to it must be too.
    #[thread_kind = MainThreadOnly]
    #[name = "TaskAuthPresentationContext"]
    struct PresentationContext;

    unsafe impl NSObjectProtocol for PresentationContext {}

    unsafe impl ASWebAuthenticationPresentationContextProviding for PresentationContext {
        #[unsafe(method_id(presentationAnchorForWebAuthenticationSession:))]
        // `keyWindow`/`windows` are deprecated in favour of scenes; this app
        // has one scene and one window, and the deprecated pair is the one
        // that needs no scene bookkeeping.
        #[allow(deprecated)]
        fn anchor(&self, _session: &ASWebAuthenticationSession) -> Retained<ASPresentationAnchor> {
            // This delegate method is invoked on the main thread.
            let mtm = MainThreadMarker::new().expect("presentation anchor asked off the main thread");
            let app = UIApplication::sharedApplication(mtm);
            let window = app
                .keyWindow()
                .or_else(|| app.windows().firstObject())
                .expect("an application window to present the sign-in over");
            // `ASPresentationAnchor` is `UIWindow` on iOS; the bindings spell
            // the alias as `NSObject`, which a `UIWindow` is.
            unsafe { Retained::cast_unchecked(window) }
        }
    }
);

impl PresentationContext {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

/// The most recent session and its context provider, kept alive at least
/// until the next sign-in: a released `ASWebAuthenticationSession` dismisses
/// itself mid-flow.
struct Live {
    _session: Retained<ASWebAuthenticationSession>,
    _context: Retained<PresentationContext>,
}

// SAFETY: the retained objects are only touched from the main thread; the
// mutex exists to hand the pair between the start and completion call sites,
// both of which run there.
unsafe impl Send for Live {}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);

/// Open `url` in the system's sheet; `done` is called once with the callback
/// URL, or why there is none.
fn authenticate(url: &str, done: Box<dyn FnOnce(Result<String, String>) + Send + 'static>) {
    let Some(mtm) = MainThreadMarker::new() else {
        done(Err("sign-in must start on the main thread".to_owned()));
        return;
    };
    let Some(ns_url) = NSURL::URLWithString(&NSString::from_str(url)) else {
        done(Err("the authorize URL did not parse".to_owned()));
        return;
    };
    let scheme = NSString::from_str(SCHEME);

    let done = Arc::new(Mutex::new(Some(done)));
    let handler = RcBlock::new(move |callback: *mut NSURL, error: *mut NSError| {
        let outcome = if !callback.is_null() {
            // SAFETY: non-null, handed to us for the duration of the call by
            // the framework.
            let url = unsafe { &*callback };
            url.absoluteString()
                .map(|text| text.to_string())
                .ok_or_else(|| "the callback URL had no string form".to_owned())
        } else if !error.is_null() {
            let error = unsafe { &*error };
            // Code 1 is ASWebAuthenticationSessionErrorCanceledLogin: the
            // person dismissed the sheet.
            if error.code() == 1 {
                Err("sign-in cancelled".to_owned())
            } else {
                Err(error.localizedDescription().to_string())
            }
        } else {
            Err("the sign-in ended without a result".to_owned())
        };
        if let Some(done) = done.lock().ok().and_then(|mut done| done.take()) {
            done(outcome);
        }
        // Deliberately NOT releasing `LIVE` here: this block is retained by
        // the session it would release. The next sign-in replaces the pair.
    });

    // `RcBlock` derefs to the block the framework wants a pointer to; the
    // session copies/retains it, so `handler` may drop at the end of this call.
    let handler_ptr = std::ptr::from_ref(&*handler).cast_mut();
    // The scheme form runs on every iOS this app supports and is what the
    // issuer's registration matches.
    #[allow(deprecated)]
    let session = unsafe {
        ASWebAuthenticationSession::initWithURL_callbackURLScheme_completionHandler(
            ASWebAuthenticationSession::alloc(),
            &ns_url,
            Some(&scheme),
            handler_ptr,
        )
    };
    let context = PresentationContext::new(mtm);
    unsafe {
        session.setPresentationContextProvider(Some(ProtocolObject::from_ref(&*context)));
        // Share Safari's cookies: that is what makes one sign-in at the
        // issuer cover every FastTrackStudio app on the device.
        session.setPrefersEphemeralWebBrowserSession(false);
    }
    let started = unsafe { session.start() };
    if started {
        if let Ok(mut live) = LIVE.lock() {
            *live = Some(Live {
                _session: session,
                _context: context,
            });
        }
    }
}

/// Sign in at `issuer` in the system's sheet, as the client the issuer
/// registered the app's scheme for.
pub async fn sign_in(issuer: &Issuer, attempt: Attempt) -> Result<Browser, String> {
    let issuer = Issuer {
        issuer: issuer.issuer.clone(),
        client_id: CLIENT.to_string(),
    };
    let redirect = format!("{SCHEME}://auth/callback");
    let (tell, hear) = futures_channel::oneshot::channel::<Result<String, String>>();
    let tell = Mutex::new(Some(tell));
    authenticate(
        &authorize_url(&issuer, &redirect, &attempt),
        Box::new(move |outcome| {
            if let Some(tell) = tell.lock().ok().and_then(|mut tell| tell.take()) {
                let _ = tell.send(outcome);
            }
        }),
    );
    let callback = hear.await.map_err(|_| "the sign-in sheet went away".to_string())??;
    let search = callback.split_once('?').map(|(_, query)| format!("?{query}")).unwrap_or_default();
    let code = parse_callback(&search, Some(&attempt.state)).map_err(|why| why.to_string())?;
    let tokens = crate::account::trade_code(&issuer, &code, &redirect, &attempt).await?;
    Ok(Browser::Signed(Box::new(tokens)))
}

/// Open a link the system's way: `UIApplication` hands a custom scheme
/// (Season's) to the app that has it, and a web link to Safari.
pub fn open_url(url: &str) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(target) = NSURL::URLWithString(&NSString::from_str(url)) else {
        return;
    };
    let app = UIApplication::sharedApplication(mtm);
    // SAFETY: a URL and no options; no completion is asked for.
    unsafe { app.openURL_options_completionHandler(&target, &NSDictionary::new(), None) };
}
