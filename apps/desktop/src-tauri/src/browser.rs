//! One visit to a sign-in page. A computer uses the person's own browser and a port of its own to come
//! back to. An iPhone has a browser sheet for this that hands the answer to the app that opened it.
use std::future::Future;

use tauri::AppHandle;
use timebox_google::{Error, SIGN_IN_WAIT};
use tokio::sync::Notify;

use crate::Answer;

/// `at` makes the page's address from where to come back to, the challenge and the state. `finish`
/// gets the code and what the challenge was made from.
#[cfg(not(target_os = "ios"))]
pub async fn sign_in<T, Fut: Future<Output = Answer<T>>>(
    app: &AppHandle,
    at: impl FnOnce(&str, &str, &str) -> String,
    cancel: &Notify,
    finish: impl FnOnce(String, String) -> Fut,
) -> Answer<T> {
    use tauri_plugin_opener::OpenerExt;
    let done = timebox_google::round_trip(
        |back, p, state| {
            let _ = app
                .opener()
                .open_url(at(back, &p.challenge, state), None::<&str>);
        },
        cancel,
        SIGN_IN_WAIT,
        timebox_google::SIGNED_IN_PAGE,
        |code, verifier, _| async move { finish(code, verifier).await.map_err(Error::Save) },
    )
    .await;
    #[cfg(desktop)]
    crate::desk::show(app);
    done.map_err(plain)
}

/// Without "Google", which it may not have been.
fn plain(e: Error) -> String {
    match e {
        Error::SignIn(why) => format!("Signing in did not work: {why}"),
        e => e.to_string(),
    }
}

#[cfg(target_os = "ios")]
pub async fn sign_in<T, Fut: Future<Output = Answer<T>>>(
    app: &AppHandle,
    at: impl FnOnce(&str, &str, &str) -> String,
    cancel: &Notify,
    finish: impl FnOnce(String, String) -> Fut,
) -> Answer<T> {
    use timebox_google::{pkce, query_param, random_token};
    const SCHEME: &str = "studio.turtlebox.timebox";
    let p = pkce().map_err(plain)?;
    let state = random_token(16).map_err(plain)?;
    let page = at(&format!("{SCHEME}://signin"), &p.challenge, &state);
    let end = tokio::select! {
        r = tokio::time::timeout(SIGN_IN_WAIT, sheet::open(app, page, SCHEME)) => {
            r.map_err(|_| "Signing in took too long. Try again.")??
        }
        () = cancel.notified() => {
            sheet::close(app);
            return Err("You stopped signing in.".into());
        }
    };
    let query = end.split_once('?').map_or("", |(_, q)| q);
    if query_param(query, "state").as_deref() != Some(&state) {
        return Err("Signing in did not work. Try again.".into());
    }
    match query_param(query, "code") {
        Some(code) => finish(code, p.verifier).await,
        None if query_param(query, "error").as_deref() == Some("access_denied") => {
            Err("You stopped signing in.".into())
        }
        None => Err("Signing in did not work. Try again.".into()),
    }
}

#[cfg(target_os = "ios")]
#[allow(unsafe_code)]
mod sheet {
    use std::cell::{Cell, RefCell};

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::{class, define_class, msg_send, AllocAnyThread, DefinedClass};
    use objc2_foundation::{NSError, NSString, NSURL};
    use tauri::{AppHandle, Manager};

    use crate::Answer;

    define_class!(
        // SAFETY: NSObject has no rules for subclasses, and this has no Drop.
        #[unsafe(super(NSObject))]
        #[name = "TimeBoxSignInWindow"]
        #[ivars = Retained<AnyObject>]
        struct Window;

        impl Window {
            #[unsafe(method_id(presentationAnchorForWebAuthenticationSession:))]
            fn anchor(&self, _session: &AnyObject) -> Retained<AnyObject> {
                self.ivars().clone()
            }
        }
    );

    thread_local! {
        /// iOS keeps neither of them itself. Only the main thread has any.
        static OPEN: RefCell<Option<(Retained<AnyObject>, Retained<Window>)>> = const { RefCell::new(None) };
    }

    pub async fn open(app: &AppHandle, page: String, scheme: &'static str) -> Answer<String> {
        let (tell, told) = tokio::sync::oneshot::channel::<Answer<String>>();
        let window = app.get_webview_window("main").ok_or("No window")?;
        let shown = window.with_webview(move |webview| {
            let tell = Cell::new(Some(tell));
            let say = move |r: Answer<String>| {
                if let Some(tell) = tell.take() {
                    let _ = tell.send(r);
                }
            };
            let ended = RcBlock::new(move |url: *mut NSURL, _error: *mut NSError| {
                // SAFETY: iOS gives either a valid URL or none.
                let url = unsafe { url.as_ref() }.and_then(|u| u.absoluteString());
                // Without one the person closed the sheet, or it could not be shown.
                say(url
                    .map(|u| u.to_string())
                    .ok_or_else(|| "You stopped signing in.".into()));
            });
            let Some(url) = NSURL::URLWithString(&NSString::from_str(&page)) else {
                return;
            };
            let view = webview.inner().cast::<AnyObject>();
            // SAFETY: this runs on the main thread. `view` is the WKWebView, and the messages are those of
            // ASWebAuthenticationSession and UIView, with the types Apple documents.
            unsafe {
                let ui: Option<Retained<AnyObject>> = msg_send![view, window];
                let Some(ui) = ui else { return };
                let window = Window::alloc().set_ivars(ui);
                let window: Retained<Window> = msg_send![super(window), init];
                let new: objc2::rc::Allocated<AnyObject> =
                    msg_send![class!(ASWebAuthenticationSession), alloc];
                let session: Retained<AnyObject> = msg_send![
                    new,
                    initWithURL: &*url,
                    callbackURLScheme: &*NSString::from_str(scheme),
                    completionHandler: &*ended
                ];
                let () = msg_send![&*session, setPresentationContextProvider: &*window];
                OPEN.with(|o| *o.borrow_mut() = Some((session.clone(), window)));
                let _started: bool = msg_send![&*session, start];
            }
        });
        shown.map_err(|e| e.to_string())?;
        told.await
            .unwrap_or_else(|_| Err("The sign-in page could not be shown.".into()))
    }

    pub fn close(app: &AppHandle) {
        let _ = app.run_on_main_thread(|| {
            if let Some((session, _)) = OPEN.with(|o| o.borrow_mut().take()) {
                // SAFETY: the session is one that `open` made on this same thread.
                let () = unsafe { msg_send![&*session, cancel] };
            }
        });
    }
}
