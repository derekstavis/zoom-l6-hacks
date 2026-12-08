use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Fields, Meta, Token, punctuated::Punctuated};

pub(super) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            input,
            "ConfigValue can only be derived for an enum",
        ));
    };
    let mut has_u32_repr = false;
    for attr in &input.attrs {
        if attr.path().is_ident("repr") {
            let reprs = attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
            has_u32_repr |= reprs.iter().any(|repr| repr.path().is_ident("u32"));
        }
    }
    if !has_u32_repr {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "ConfigValue requires #[repr(u32)]",
        ));
    }
    for variant in &data.variants {
        if !matches!(variant.fields, Fields::Unit) || variant.discriminant.is_none() {
            return Err(syn::Error::new_spanned(
                variant,
                "ConfigValue requires unit variants with explicit discriminants",
            ));
        }
    }

    let name = &input.ident;
    let variants = data.variants.iter().map(|variant| &variant.ident);
    Ok(quote! {
        impl crate::patch_api::config::ConfigValue for #name {
            fn encode(self) -> u32 {
                self as u32
            }

            fn decode(raw: u32) -> ::core::option::Option<Self> {
                match raw {
                    #(value if value == Self::#variants as u32 => {
                        ::core::option::Option::Some(Self::#variants)
                    },)*
                    _ => ::core::option::Option::None,
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    #[test]
    fn rejects_unsupported_types_and_implicit_encodings() {
        for (input, expected) in [
            (
                parse_quote!(
                    struct Setting;
                ),
                "only be derived for an enum",
            ),
            (
                parse_quote!(
                    enum Setting {
                        On = 1,
                    }
                ),
                "requires #[repr(u32)]",
            ),
            (
                parse_quote!(
                    #[repr(u32)]
                    enum Setting {
                        On,
                    }
                ),
                "unit variants with explicit discriminants",
            ),
            (
                parse_quote!(
                    #[repr(u32)]
                    enum Setting {
                        On(u8) = 1,
                    }
                ),
                "unit variants with explicit discriminants",
            ),
        ] {
            assert!(expand(&input).unwrap_err().to_string().contains(expected));
        }
    }
}
