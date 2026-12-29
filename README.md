# tucan

package static websites into a single binary

## CURRENT STATUS: _Caveat Emptor_

This is a hobby project that is currently the simplest possible thing that (more-or-less) works. It has a _lot_ of rough edges, very little in the way of error-handling or testing, and should not be trusted for any kind of production workload.

**THIS IS NOT PRODUCTION-READY! You have been warned**.

## What is it?

[tucan](https://github.com/cliffeh/tucan) is a program for packaging static websites. The idea is to be able to create a single distributable binary that is capable of serving static content without the content itself having to also be distributed. If that sounds interesting, then read on...

## How do I use it?

The above will 

You give it an input directory of static files and it outputs a single binary file with no external dependencies that can be used to serve those files over HTTP. Note that in order to compile said binary you must have `rustc` installed.

## Why does it exist?

Why not? There may not actually be a use case for a tool like this, but I implemented similar in C a while back (see: [canner](https://github.com/cliffeh/canner)) and it's fashionable these days to reimplement things in Rust, so I did so.

## Links

* [canner](https://github.com/cliffeh/canner)
* [Sample HTML Files](https://samplelib.com/sample-html.html)
