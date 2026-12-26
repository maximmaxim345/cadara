#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The macro behind `texts::area!`, which that crate documents.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use std::path::Path;
use syn::parse::{Parse, ParseStream};
use syn::{Ident, LitStr, Token, Visibility};
use text_catalog::{read_area, Form, Piece, Text, Wording};

/// `area!(words, "settings")`, for tests with the folder of a catalog of their own after it.
struct Asked {
    visibility: Visibility,
    module: Ident,
    area: LitStr,
    folder: Option<LitStr>,
}

impl Parse for Asked {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let visibility = input.parse()?;
        let module = input.parse()?;
        input.parse::<Token![,]>()?;
        let area = input.parse()?;
        let more = input.parse::<Option<Token![,]>>()?;
        let folder = more.map(|_| input.parse()).transpose()?;
        Ok(Self {
            visibility,
            module,
            area,
            folder,
        })
    }
}

/// Makes a module with one function per text of an area, see `texts`.
#[proc_macro]
pub fn area(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let asked = syn::parse_macro_input!(input as Asked);
    module(&asked)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn module(asked: &Asked) -> syn::Result<TokenStream> {
    let failed = |why: &dyn std::fmt::Display| syn::Error::new(asked.area.span(), why);
    let own = std::env::var("CARGO_MANIFEST_DIR").map_err(|why| failed(&why))?;
    let folder = (asked.folder.as_ref()).map_or_else(|| "../../texts".to_owned(), LitStr::value);
    let folder = Path::new(&own).join(folder);
    let area = read_area(&folder, &asked.area.value()).map_err(|why| failed(&why))?;
    let flaws = area.flaws.iter().map(|flaw| failed(flaw));
    if let Some(flaws) = flaws.reduce(|mut all, flaw| {
        all.combine(flaw);
        all
    }) {
        return Err(flaws);
    }
    let watched = area.files.iter().map(|file| {
        let file = file.to_string_lossy();
        quote!(
            const _: &str = include_str!(#file);
        )
    });
    let functions = area.texts.iter().map(function);
    let Asked {
        visibility, module, ..
    } = asked;
    let about = format!("The texts of `texts/en/{}.ftl`.", asked.area.value());
    Ok(quote! {
        #[doc = #about]
        #[allow(dead_code, clippy::all, clippy::pedantic, clippy::nursery)]
        #visibility mod #module {
            #(#watched)*
            #(#functions)*
        }
    })
}

fn function(text: &Text) -> TokenStream {
    let name = Ident::new(&text.id.replace(['-', '.'], "_"), Span::call_site());
    let doc = format!("```text\n{}\n```\n\n{}", text.source, text.note);
    let gaps = text.gaps.iter().map(|gap| {
        let name = gap_name(&gap.name);
        if gap.number {
            quote!(#name: impl ::texts::Count)
        } else {
            quote!(#name: impl ::core::fmt::Display)
        }
    });
    let counts = text.gaps.iter().filter(|gap| gap.number).map(|gap| {
        let name = gap_name(&gap.name);
        quote!(let #name = ::texts::Count::count(#name);)
    });
    let plain = text.gaps.is_empty();
    let said = if plain {
        quote!(&'static str)
    } else {
        quote!(::std::string::String)
    };
    let test_language = said_by(&text.test_language, plain, "en");
    let translations = text.translations.iter().map(|(language, wording)| {
        let words = said_by(wording, plain, language);
        quote!(#language => #words,)
    });
    let english = said_by(&text.english, plain, "en");
    quote! {
        #[doc = #doc]
        #[must_use]
        pub fn #name(#(#gaps),*) -> #said {
            #(#counts)*
            let language = ::texts::language();
            if ::texts::HAS_TEST_LANGUAGE && language == ::texts::TEST {
                return #test_language;
            }
            match language.code() {
                #(#translations)*
                _ => #english,
            }
        }
    }
}

fn gap_name(name: &str) -> Ident {
    format_ident!("gap_{}", name.replace('-', "_"))
}

fn said_by(wording: &Wording, plain: bool, language: &str) -> TokenStream {
    let say = |pieces: &[Piece]| {
        if plain {
            let words = pieces.iter().map(|piece| match piece {
                Piece::Words(words) => words.as_str(),
                _ => unreachable!("a text without gaps holds only words"),
            });
            let words: String = words.collect();
            quote!(#words)
        } else {
            // Another language has rules of its own, which only the one in use brings.
            let rules = if language == "en" {
                quote!(::texts::ENGLISH)
            } else {
                quote!(language)
            };
            let pushes = pushes(pieces, &rules);
            quote!({
                let mut said = ::std::string::String::new();
                #pushes
                said
            })
        }
    };
    let words = say(&wording.words);
    match wording.touch.as_deref().map(say) {
        Some(touch) => quote!(if ::texts::for_finger() { #touch } else { #words }),
        None => words,
    }
}

fn pushes(pieces: &[Piece], rules: &TokenStream) -> TokenStream {
    let pushes = pieces.iter().map(|piece| match piece {
        Piece::Words(words) => quote!(said.push_str(#words);),
        Piece::Gap(gap) => {
            let gap = gap_name(gap);
            quote! {
                let _ = ::core::fmt::Write::write_fmt(&mut said, ::core::format_args!("{}", #gap));
            }
        }
        Piece::Choice { gap, forms, other } => {
            let gap = gap_name(gap);
            let forms = forms.iter().map(|(form, words)| {
                let words = pushes(words, rules);
                let plural = |form: &str| {
                    let form = Ident::new(form, Span::call_site());
                    quote!(#rules.plural(#gap) == ::texts::Plural::#form)
                };
                let fits = match form {
                    Form::Exactly(number) => quote!(#gap == #number),
                    Form::Zero => plural("Zero"),
                    Form::One => plural("One"),
                    Form::Two => plural("Two"),
                    Form::Few => plural("Few"),
                    Form::Many => plural("Many"),
                    Form::Other => plural("Other"),
                };
                quote!(if #fits { #words } else)
            });
            let other = pushes(other, rules);
            quote!(#(#forms)* { #other })
        }
        Piece::Named(_) => unreachable!("reading an area puts the named words in place"),
    });
    quote!(#(#pushes)*)
}
