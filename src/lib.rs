#![allow(non_snake_case)]

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::parse::{Parse, ParseStream, Parser};
use syn::{
    Attribute, Expr, ExprLit, ImplItem, ItemImpl, ItemStruct, Lit, Meta, Result, Token, Type,
    parse_macro_input, punctuated::Punctuated,
};

#[proc_macro_attribute]
pub fn Crud(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as ItemStruct);
    let options = parse_macro_input!(args as CrudOptionsArgs);
    let ty = &item.ident;
    let target = options.target.unwrap_or_else(|| ty.to_string());
    let model = match options.model {
        Some(ModelArg::Type(model)) => quote!(::std::any::type_name::<#model>()),
        Some(ModelArg::Name(model)) => quote!(#model),
        None => quote!(::std::any::type_name::<Self>()),
    };
    let validation = options
        .validation
        .map(|value| quote!(options.validation = Some(#value);));
    let limit = options
        .limit
        .map(|value| quote!(options.query.limit = Some(#value);));
    let max_limit = options
        .max_limit
        .map(|value| quote!(options.query.max_limit = Some(#value);));
    let always_paginate = options
        .always_paginate
        .map(|value| quote!(options.query.always_paginate = #value;));
    let soft_delete = options
        .soft_delete
        .map(|value| quote!(options.query.soft_delete = #value;));

    quote! {
        #item

        impl #ty {
            pub fn crud_options() -> ::crud::MergedCrudOptions {
                let mut options = ::crud::CrudOptions::new(::crud::ModelOptions::new(#model));
                #validation
                #limit
                #max_limit
                #always_paginate
                #soft_delete
                options.into()
            }

            pub fn register_crud_metadata() {
                ::crud::R::set_crud_options(Self::crud_options(), #target);
            }
        }
    }
    .into()
}

#[proc_macro_attribute]
pub fn CrudAuth(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as ItemStruct);
    let options = parse_macro_input!(args as CrudAuthArgs);
    let ty = &item.ident;
    let target = options.target.unwrap_or_else(|| ty.to_string());
    let property = options
        .property
        .map(|value| quote!(auth.property = Some(#value.to_string());));

    quote! {
        #item

        impl #ty {
            pub fn crud_auth_options() -> ::crud::AuthOptions {
                let mut auth = ::crud::AuthOptions::default();
                #property
                auth
            }

            pub fn register_crud_auth_metadata() {
                ::crud::R::set_crud_auth_options(Self::crud_auth_options(), #target);
            }
        }
    }
    .into()
}

#[proc_macro_attribute]
pub fn CrudRoutes(_args: TokenStream, input: TokenStream) -> TokenStream {
    let mut item = parse_macro_input!(input as ItemImpl);
    let owner_ty = match item.self_ty.as_ref() {
        Type::Path(path) => path,
        _ => {
            return syn::Error::new_spanned(
                &item.self_ty,
                "CrudRoutes can only decorate impl Type",
            )
            .to_compile_error()
            .into();
        }
    };

    let mut registrations = Vec::new();
    for impl_item in item.items.iter_mut() {
        let ImplItem::Fn(method) = impl_item else {
            continue;
        };
        let method_name = method.sig.ident.to_string();
        let mut retained = Vec::new();
        for attr in method.attrs.drain(..) {
            match crud_method_attr(&attr, &method_name) {
                Some(expr) => registrations.push(expr),
                None => retained.push(attr),
            }
        }
        method.attrs = retained;
    }

    quote! {
        #item

        impl #owner_ty {
            pub fn register_crud_routes_metadata() {
                let target = ::std::any::type_name::<Self>();
                #(#registrations)*
            }
        }
    }
    .into()
}

fn crud_method_attr(attr: &Attribute, method_name: &str) -> Option<TokenStream2> {
    match attr_name(attr)?.as_str() {
        "Override" | "override_route" => {
            let route = first_string(attr);
            let handler = method_name.to_owned();
            let route_expr = route
                .map(|route| quote!(#route.parse().ok()))
                .unwrap_or_else(|| quote!(None));
            Some(quote!(::crud::override_route(target, #handler, #route_expr);))
        }
        "ParsedBody" | "parsed_body" => {
            let index = first_usize(attr).unwrap_or(0);
            let handler = method_name.to_owned();
            Some(quote!(::crud::parsed_body(target, #handler, #index);))
        }
        "ParsedRequest" | "parsed_request" => {
            let index = first_usize(attr).unwrap_or(0);
            let handler = method_name.to_owned();
            Some(quote! {
                let args = ::crud::R::set_parsed_request_arg(#index);
                ::crud::R::set_route_args(args, target, #handler);
            })
        }
        "FeatureAction" | "feature_action" => {
            let action = first_string(attr)?;
            let handler = method_name.to_owned();
            let action_expr = action_expr(&action)?;
            Some(quote!(::crud::R::set_action(#action_expr, target, #handler);))
        }
        _ => None,
    }
}

fn action_expr(action: &str) -> Option<TokenStream2> {
    match action {
        "Read-All" | "ReadAll" | "getManyBase" => Some(quote!(::crud::CrudActions::ReadAll)),
        "Read-One" | "ReadOne" | "getOneBase" => Some(quote!(::crud::CrudActions::ReadOne)),
        "Create-One" | "CreateOne" | "createOneBase" => {
            Some(quote!(::crud::CrudActions::CreateOne))
        }
        "Create-Many" | "CreateMany" | "createManyBase" => {
            Some(quote!(::crud::CrudActions::CreateMany))
        }
        "Update-One" | "UpdateOne" | "updateOneBase" => {
            Some(quote!(::crud::CrudActions::UpdateOne))
        }
        "Replace-One" | "ReplaceOne" | "replaceOneBase" => {
            Some(quote!(::crud::CrudActions::ReplaceOne))
        }
        "Delete-One" | "DeleteOne" | "deleteOneBase" => {
            Some(quote!(::crud::CrudActions::DeleteOne))
        }
        "Recover-One" | "RecoverOne" | "recoverOneBase" => {
            Some(quote!(::crud::CrudActions::RecoverOne))
        }
        _ => None,
    }
}

#[derive(Default)]
struct CrudOptionsArgs {
    model: Option<ModelArg>,
    target: Option<String>,
    validation: Option<bool>,
    limit: Option<usize>,
    max_limit: Option<usize>,
    always_paginate: Option<bool>,
    soft_delete: Option<bool>,
}

enum ModelArg {
    Type(Type),
    Name(String),
}

impl Parse for CrudOptionsArgs {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut options = Self::default();
        while !input.is_empty() {
            let ident: syn::Ident = input.parse()?;
            input.parse::<Token![=]>()?;
            match ident.to_string().as_str() {
                "model" => options.model = Some(parse_model_arg(input)?),
                "target" => options.target = Some(parse_string(input)?),
                "validation" => options.validation = Some(parse_bool(input)?),
                "limit" => options.limit = Some(parse_usize(input)?),
                "max_limit" | "maxLimit" => options.max_limit = Some(parse_usize(input)?),
                "always_paginate" | "alwaysPaginate" => {
                    options.always_paginate = Some(parse_bool(input)?)
                }
                "soft_delete" | "softDelete" => options.soft_delete = Some(parse_bool(input)?),
                _ => return Err(syn::Error::new_spanned(ident, "unsupported Crud option")),
            }
            eat_comma(input)?;
        }
        Ok(options)
    }
}

#[derive(Default)]
struct CrudAuthArgs {
    target: Option<String>,
    property: Option<String>,
}

impl Parse for CrudAuthArgs {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut options = Self::default();
        while !input.is_empty() {
            let ident: syn::Ident = input.parse()?;
            input.parse::<Token![=]>()?;
            match ident.to_string().as_str() {
                "target" => options.target = Some(parse_string(input)?),
                "property" => options.property = Some(parse_string(input)?),
                _ => {
                    return Err(syn::Error::new_spanned(
                        ident,
                        "unsupported CrudAuth option",
                    ));
                }
            }
            eat_comma(input)?;
        }
        Ok(options)
    }
}

fn parse_model_arg(input: ParseStream<'_>) -> Result<ModelArg> {
    if input.peek(Lit) {
        Ok(ModelArg::Name(parse_string(input)?))
    } else {
        Ok(ModelArg::Type(input.parse()?))
    }
}

fn parse_string(input: ParseStream<'_>) -> Result<String> {
    input.parse::<Lit>()?.require_string()
}

fn parse_bool(input: ParseStream<'_>) -> Result<bool> {
    match input.parse::<Lit>()? {
        Lit::Bool(value) => Ok(value.value),
        lit => Err(syn::Error::new_spanned(lit, "expected boolean literal")),
    }
}

fn parse_usize(input: ParseStream<'_>) -> Result<usize> {
    match input.parse::<Lit>()? {
        Lit::Int(value) => value.base10_parse(),
        lit => Err(syn::Error::new_spanned(lit, "expected integer literal")),
    }
}

fn eat_comma(input: ParseStream<'_>) -> Result<()> {
    if input.peek(Token![,]) {
        input.parse::<Token![,]>()?;
    }
    Ok(())
}

trait RequireString {
    fn require_string(self) -> Result<String>;
}

impl RequireString for Lit {
    fn require_string(self) -> Result<String> {
        match self {
            Lit::Str(value) => Ok(value.value()),
            _ => Err(syn::Error::new_spanned(self, "expected string literal")),
        }
    }
}

fn attr_name(attr: &Attribute) -> Option<String> {
    attr.path()
        .segments
        .last()
        .map(|segment| segment.ident.to_string())
}

fn first_string(attr: &Attribute) -> Option<String> {
    attr_args(attr).first().and_then(lit_string)
}

fn first_usize(attr: &Attribute) -> Option<usize> {
    attr_args(attr).first().and_then(lit_usize)
}

fn attr_args(attr: &Attribute) -> Vec<Expr> {
    let Meta::List(list) = &attr.meta else {
        return Vec::new();
    };
    Punctuated::<Expr, Token![,]>::parse_terminated
        .parse2(list.tokens.clone())
        .map(|items| items.into_iter().collect())
        .unwrap_or_default()
}

fn lit_string(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Lit(ExprLit {
            lit: Lit::Str(value),
            ..
        }) => Some(value.value()),
        _ => None,
    }
}

fn lit_usize(expr: &Expr) -> Option<usize> {
    match expr {
        Expr::Lit(ExprLit {
            lit: Lit::Int(value),
            ..
        }) => value.base10_parse().ok(),
        _ => None,
    }
}
