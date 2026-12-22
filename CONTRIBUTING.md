# Contributing

This library reads medical data, so it must be possible to see later why each
change was made, how it was tested and who approved it.

**Never put patient data in an issue, a pull request or the repository.** That
includes screenshots, file names and values copied from a file. Describe the
file, or build a small one in code as the tests do.

## From idea to release

1. **Issue.** Every change starts with one. It says what the problem is and when
   it is solved.
2. **Branch.** From `main`, named after the change, such as `feat/typed-columns`
   or `fix/odd-length`.
3. **Pull request.** One issue per pull request, with `Closes #<issue>` in the
   description. Add a line to `CHANGELOG.md` if users notice the change.
4. **Tests.** CI has to pass on Linux, Windows and macOS. A fix or a new rule has a
   test that fails without it.
5. **Approval.** The maintainer approves every pull request before it is merged.
   GitHub does not let people approve their own pull request. When the
   maintainer's account opened it, a comment saying it is approved takes its place.
6. **Merge.** Squash, so that `main` has one commit per change.
7. **Release.** See below.

How to build and test is in the [README](README.md#development).

## Versions

The version is in `Cargo.toml` under `[workspace.package]` and applies to all
languages. It follows [Semantic Versioning](https://semver.org). Before 1.0, a
minor version may contain breaking changes. These count as breaking:

- a changed or removed column, or a different meaning of one
- different values for the same file, also when the old ones were wrong
- refusing a file that used to be read

## Releasing

1. Open a pull request that sets the version and moves the entries under
   "Unreleased" in `CHANGELOG.md` to a section for that version.
2. After approval and merge, tag that commit on `main` with the version, such as
   `v0.2.0`, and push the tag.
