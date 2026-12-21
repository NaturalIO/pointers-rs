//! Intrusive Reference Counter (Irc)
//!
//! `Irc` is an intrusive reference counting smart pointer, similar to `Arc` but without weak reference support.
//! It requires the inner type to implement [IrcItem] trait to provide a counter field.
//!
//! The underlayer of `Irc` can be any types implementing `Pointer` (default to be Box),
//! unlike `Arc` which wrap a hidden ArcInner on your inner types,
//! Irc use the pointer of your inner types by [Pointer::into_raw]
//!
//! The atomic ordering is mostly the same with std `Arc` (miri test cases verified)
//!
//! # Benefits
//!
//! - No need to manual implementing the inc / dec on counter.
//!
//! - No enforced weak counter if you don't need it (every atomic op has cost).
//!
//! - Customized counter type (not limited to AtomicUsize)
//!
//! - [IrcItem::on_drop] in the trait allow you to have the ownship of underlying inner memory after
//!   the reference count of Irc is dropped. And you only need to define the drop behavior once,
//!   instead of write the same logic `Arc::into_inner` in every possible places
//!   (If forgetting so make your code block and hard to debug).
//!
//! - Using `Irc` to wrap a `Box`, no additional memory allocation and memory fragmentation, no
//!   additional dereference cost (than using `Arc<Box<T>>`)
//!
//! - You can allocate a box from the time of its birth and wrap it will `Irc` for temporary usage,
//!   don't need to move bytes from / to stack. (especially when the inner object is large)
//!
//! - Advanced usage, multiple layer customized counter, on the same heap object, while preserving
//!   the safe boundary
//!
//! # Example
//!
//! The follow example shows `Irc` wrapping a `Box` (You can also the same to Change the param P with `Arc`, or other [Pointer](crate::Pointer) type)
//!
//! ```rust
//! use pointers::irc::{Irc, IrcItem};
//! use core::sync::atomic::{AtomicUsize, AtomicBool, Ordering};
//! use crossfire::oneshot;
//! use std::thread;
//! use std::time::Duration;
//!
//! // Usually we use Irc for some large structure, but we show a simple demo here.
//! struct MyItem {
//!     is_done: AtomicBool,
//!     counter: AtomicUsize,
//!     done_tx: Option<oneshot::TxOneshot<Box<MyItem>>>,
//! }
//!
//! // short form for `IrcItem<P=Box<Self>, Tag=()>`
//! unsafe impl IrcItem for MyItem {
//!     type Counter = AtomicUsize;
//!     fn counter(&self) -> &Self::Counter {
//!         &self.counter
//!     }
//!
//!     // overwrite default behavior to send the item through channel
//!     fn on_drop(mut this: Box<Self>) {
//!         let done_tx = this.done_tx.take().unwrap();
//!         done_tx.send(this);
//!     }
//! }
//!
//! let (done_tx, done_rx) = oneshot::oneshot();
//! let boxed_item = Box::new(MyItem {
//!     is_done: AtomicBool::new(false),
//!     counter: AtomicUsize::new(0),
//!     done_tx: Some(done_tx),
//! });
//!
//! // Convert from Box to Irc, which does not have additional allocation.
//! let item = Irc::<Box<_>, _>::from(boxed_item);
//! thread::spawn(move || {
//!     thread::sleep(Duration::from_secs(1));
//!     item.is_done.store(true, Ordering::SeqCst);
//!     drop(item);
//! });
//! let item: Box<MyItem> = done_rx.recv().unwrap();
//! assert!(item.is_done.load(Ordering::SeqCst));
//! ```

use crate::{Pointer, SmartPointer};
use alloc::boxed::Box;
use atomic_traits::{
    Atomic, NumOps,
    fetch::{Add, Sub},
};
use core::fmt;
use core::marker::PhantomData;
use core::ops::Deref;
use core::ptr::NonNull;
use core::sync::atomic::{
    Ordering::{Acquire, Relaxed, Release},
    fence,
};

/// trait for types that can be wrapped by [Irc]
///
/// # Safety
///
/// Tag is for distinguish multiple Irc from the same Inner type.
/// When implement multiple types of Irc from the same object,
/// you must make sure they don't have overlapped Counter fields.
pub unsafe trait IrcItem<P = Box<Self>, Tag = ()>: Sized + Send + Sync
where
    <Self::Counter as Atomic>::Type: From<u8> + PartialEq,
    P: Pointer<Target = Self>,
{
    /// The type of counter
    type Counter: NumOps;

    /// return reference to the field of counter
    fn counter(&self) -> &Self::Counter;

    /// The default behavior for Irc is dropping the inner smart pointer type.
    ///
    /// You can overwrite this if you want to send the inner somewhere.
    #[inline(always)]
    fn on_drop(_this: P) {}

    #[inline]
    fn strong_count(&self) -> <Self::Counter as Atomic>::Type {
        self.counter().load(Relaxed)
    }
}

/// Intrusive reference counter, which support conversion between `P`.
///
/// It does not support weak reference.
pub struct Irc<P, Tag = ()>
where
    P: Pointer,
    P::Target: IrcItem<P, Tag>,
{
    inner: NonNull<P::Target>,
    _phan: PhantomData<fn(&P, Tag)>,
}

impl<P, Tag> Irc<P, Tag>
where
    P: SmartPointer,
    P::Target: IrcItem<P, Tag>,
{
    /// Wrap a stack value T inside P with Irc.
    ///
    /// The counter will be reset to 1 on initialization.
    #[inline]
    pub fn new(inner: P::Target) -> Self {
        Self::from(P::new(inner))
    }
}

impl<P, Tag> SmartPointer for Irc<P, Tag>
where
    P: SmartPointer,
    P::Target: IrcItem<P, Tag>,
{
    #[inline]
    fn new(inner: P::Target) -> Self {
        Irc::new(inner)
    }
}

impl<P, Tag> From<P> for Irc<P, Tag>
where
    P: Pointer,
    P::Target: IrcItem<P, Tag>,
{
    /// Convert a [Pointer] containing `T` into Irc.
    ///
    /// The counter will be reset to 1 on initialization.
    #[inline]
    fn from(inner: P) -> Self {
        inner.as_ref().counter().store(1u8.into(), Relaxed);
        Self {
            inner: unsafe { NonNull::new_unchecked(inner.into_raw() as *mut P::Target) },
            _phan: Default::default(),
        }
    }
}

impl<P, Tag> Irc<P, Tag>
where
    P: Pointer,
    P::Target: IrcItem<P, Tag>,
{
    #[inline(always)]
    fn get_inner(&self) -> &P::Target {
        unsafe { self.inner.as_ref() }
    }

    #[inline]
    pub fn ptr_eq(this: &Self, other: &Self) -> bool {
        this.inner == other.inner
    }

    /// Wrap a [Pointer] with Irc.
    ///
    /// # Safety
    ///
    /// The counter will be increase by 1, but the previous value is not checked
    #[inline]
    pub unsafe fn from_unchecked(inner: P) -> Self {
        inner.as_ref().counter().fetch_add(1u8.into(), Relaxed);
        Self {
            inner: unsafe { NonNull::new_unchecked(inner.into_raw() as *mut P::Target) },
            _phan: Default::default(),
        }
    }

    /// If is_unique returns true, then this thread is the only owner
    ///
    /// # False negative
    ///
    /// it's possible to return false when counter drop to 1,
    /// Because of using Acquire load and Release on drop.
    ///
    /// # Example
    ///
    ///
    /// ```rust
    /// use pointers::irc::{Irc, IrcItem};
    /// use core::sync::atomic::AtomicUsize;
    ///
    /// struct Tag;
    ///
    /// struct MyItem {
    ///     value: i32,
    ///     counter: AtomicUsize,
    /// }
    ///
    /// unsafe impl IrcItem<Box<Self>, Tag> for MyItem {
    ///     type Counter = AtomicUsize;
    ///     fn counter(&self) -> &Self::Counter {
    ///         &self.counter
    ///     }
    /// }
    ///
    /// // Create a new Irc
    /// let irc1 = Irc::<Box<_>, Tag>::new(MyItem { value: 10, counter: AtomicUsize::new(0) });
    /// assert_eq!(irc1.value, 10);
    /// assert!(irc1.is_unique());
    ///
    /// // Clone the Irc
    /// let irc2 = irc1.clone();
    /// assert_eq!(irc1.strong_count(), 2);
    /// assert!(!irc1.is_unique());
    /// ```
    #[inline]
    pub fn is_unique(&self) -> bool {
        // Safety:
        // we have make sure counter reset to 1 on init.
        // although clone use Relaxed, it can never pass this fence
        self.counter().load(Acquire) == 1u8.into()
    }

    /// return mutable reference if we are the only owner
    ///
    /// # False negative
    ///
    /// It can return None even when only one reference left
    #[inline]
    pub fn get_mut(this: &mut Self) -> Option<&mut P::Target> {
        if this.is_unique() { Some(unsafe { this.inner.as_mut() }) } else { None }
    }

    /// If the ref count of Irc is 1, then unwrap and return the inner P;
    /// otherwise return None.
    #[inline]
    pub fn into_inner(this: Self) -> Option<P> {
        if this.is_unique() {
            let p = this.inner.as_ptr();
            core::mem::forget(this);
            Some(unsafe { P::from_raw(p) })
        } else {
            // auto drop
            None
        }
    }
}

impl<P, Tag> Irc<P, Tag>
where
    P: SmartPointer,
    P::Target: IrcItem<P, Tag> + Clone,
{
    /// The Cow function, the same as `Arc::make_mut()`
    ///
    /// # Example
    ///
    /// ```rust
    /// use pointers::irc::{Irc, IrcItem};
    /// use core::sync::atomic::AtomicUsize;
    ///
    /// struct Tag;
    /// struct MyItem {
    ///     value: i32,
    ///     counter: AtomicUsize,
    /// }
    ///
    /// impl Clone for MyItem {
    ///     fn clone(&self) -> Self {
    ///         Self { value: self.value, counter: AtomicUsize::new(0) }
    ///     }
    /// }
    ///
    /// unsafe impl IrcItem<Box<Self>, Tag> for MyItem {
    ///     type Counter = AtomicUsize;
    ///     fn counter(&self) -> &Self::Counter {
    ///         &self.counter
    ///     }
    /// }
    ///
    /// let mut irc1 = Irc::<Box<_>, Tag>::new(MyItem { value: 10, counter: AtomicUsize::new(0) });
    /// let irc2 = irc1.clone();
    ///
    /// // This will clone the inner item because it's shared
    /// let m = Irc::make_mut(&mut irc1);
    /// m.value = 20;
    ///
    /// assert_eq!(irc1.value, 20);
    /// assert_eq!(irc2.value, 10);
    /// ```
    #[inline]
    pub fn make_mut(this: &mut Self) -> &mut P::Target {
        if !this.is_unique() {
            let cloned_item = this.get_inner().clone();
            let mut new_irc = Self::new(cloned_item);
            core::mem::swap(this, &mut new_irc);
        }
        unsafe { this.inner.as_mut() }
    }
}

impl<P, Tag> Deref for Irc<P, Tag>
where
    P: Pointer,
    P::Target: IrcItem<P, Tag>,
{
    type Target = P::Target;
    #[inline(always)]
    fn deref(&self) -> &Self::Target {
        self.get_inner()
    }
}

impl<P, Tag> AsRef<P::Target> for Irc<P, Tag>
where
    P: Pointer,
    P::Target: IrcItem<P, Tag>,
{
    #[inline(always)]
    fn as_ref(&self) -> &P::Target {
        self.get_inner()
    }
}

// think of us as Arc, should follow it's rule for Send

unsafe impl<P, Tag> Send for Irc<P, Tag>
where
    P: Pointer + Send,
    P::Target: IrcItem<P, Tag> + Send + Sync,
{
}
unsafe impl<P, Tag> Sync for Irc<P, Tag>
where
    P: Pointer + Send + Sync,
    P::Target: IrcItem<P, Tag> + Send + Sync,
{
}

impl<P, Tag> Clone for Irc<P, Tag>
where
    P: Pointer,
    P::Target: IrcItem<P, Tag>,
{
    #[inline]
    fn clone(&self) -> Self {
        self.get_inner().counter().fetch_add(1u8.into(), Relaxed);
        Self { inner: self.inner, _phan: Default::default() }
    }
}

impl<P, Tag> Drop for Irc<P, Tag>
where
    P: Pointer,
    P::Target: IrcItem<P, Tag>,
{
    #[inline]
    fn drop(&mut self) {
        let p = self.inner.as_ptr();
        unsafe {
            if (*p).counter().fetch_sub(1u8.into(), Release) == 1u8.into() {
                fence(Acquire);
                let inner = P::from_raw(p);
                IrcItem::<P, Tag>::on_drop(inner);
            }
        }
    }
}

impl<P, Tag> fmt::Debug for Irc<P, Tag>
where
    P: Pointer,
    P::Target: IrcItem<P, Tag> + fmt::Debug,
{
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.get_inner().fmt(f)
    }
}

impl<P, Tag> fmt::Display for Irc<P, Tag>
where
    P: Pointer,
    P::Target: IrcItem<P, Tag> + fmt::Display,
{
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.get_inner().fmt(f)
    }
}

impl<P, Tag> Pointer for Irc<P, Tag>
where
    P: Pointer,
    P::Target: IrcItem<P, Tag>,
{
    type Target = P::Target;

    #[inline]
    fn as_ref(&self) -> &Self::Target {
        unsafe { self.inner.as_ref() }
    }

    /// # Safety
    ///
    /// must be pointer acquire from [Irc::into_raw()]
    #[inline]
    unsafe fn from_raw(p: *const Self::Target) -> Self {
        Self {
            inner: unsafe { NonNull::new_unchecked(p as *mut Self::Target) },
            _phan: Default::default(),
        }
    }

    #[inline]
    fn into_raw(self) -> *const Self::Target {
        let p = self.inner.as_ptr();
        core::mem::forget(self);
        p
    }
}

impl<P, Tag> crate::CloneablePointer for Irc<P, Tag>
where
    P: Pointer,
    P::Target: IrcItem<P, Tag>,
{
    #[inline]
    unsafe fn from_raw_and_clone(p: *const Self::Target) -> Self {
        let this = unsafe { Self::from_raw(p) };
        this.get_inner().counter().fetch_add(1u8.into(), Relaxed);
        this
    }
}
