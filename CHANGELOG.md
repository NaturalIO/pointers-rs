# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased

### Added

### Removed

### Changed

### Fixed

## [0.6.0] - 2026-12-14

### [Changed]

- irc: Change IrcItem definition: `IrcItem<P, Tag>`, P & Tag still have
  default type.

- irc: Change Irc definition: `Irc<P, Tag>`.
  we remove the T param, the type of P cannot be omitted.
  Tag still have default type.

- irc: Rename `Irc::with_unchecked()` to Irc::from_unchecked()`

## [0.5.0] - 2026-12-14

### Fixed

- irc: Fix IrcItem compatibility for AtomicU64 Counter

## [0.4.1] - 2026-12-13

### Fixed

- PointerSpinLock: Fix try lock condition

## [0.4.0] - 2026-11-28

### Added

- Add `Pointer::into_non_null()`

## [0.3.4] - 2026-11-28

### Added

- irc: Implement CloneablePointer

## [0.3.3] - 2026-11-28

### Added

- irc: Add into_inner

## [0.3.2]

### Fixed

- irc: Fix Send/Sync rule according to Arc (in case of wrapping `Cell` as T)

## [0.3.1]

### Fixed

- PointerSpinGuard: Relaxed Trait requirement to Pointer

## [0.3.0]

### Added

- Add lock::PointerSpinLock

## [0.2.1]

### Fixed

- Fix typo CloneablePointer

## [0.2.0] - 2026-10-13 (yanked)

### Added

- Add `CloneablePointer::from_raw_and_clone`

## [0.2.1] - 2026-10-13

### Fixed

- Fix typo of CloneablePointer
