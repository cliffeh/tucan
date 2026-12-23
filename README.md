# tucan

package static websites into a single binary

## What is it?

[tucan](https://github.com/cliffeh/tucan) is a program for packaging up static sites into a single runnable binary.

## How do I use it?

You give it an input directory of static files and it outputs a single binary file with no external dependencies that can be used to serve those files over HTTP. Note that in order to compile said binary you must have `rustc` installed.

## Why does it exist?

Why not? There may not actually be a use case for a tool like this, but I implemented similar in C a while back (see: [canner](https://github.com/cliffeh/canner)) and it's fashionable these days to reimplement things in Rust, so I did so.

## Links

* [canner](https://github.com/cliffeh/canner)
* [Sample HTML Files](https://samplelib.com/sample-html.html)
