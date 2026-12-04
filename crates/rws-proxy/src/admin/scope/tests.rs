use super::*;

fn grant(text: &str) -> Grant {
    Grant::parse(text, "test").unwrap()
}

#[test]
fn grants_parse_with_and_without_hosts() {
    assert_eq!(grant("admin"), Grant::global(Role::Admin));
    assert_eq!(grant("Operator@Shop.Example.com|www.shop.example.com"), Grant { role: Role::Operator, hosts: vec!["shop.example.com".into(), "www.shop.example.com".into()] });
    assert_eq!(grant("viewer@*.example.com").hosts, vec!["*.example.com"]);
    assert_eq!(grant("operator@shop.example.com|www.shop.example.com").label(), "operator@shop.example.com|www.shop.example.com");
    for bad in ["god", "admin@", "admin@a b", "admin@*", "admin@a.*.com", "admin@.example.com", "admin@x|"] {
        assert!(Grant::parse(bad, "[admin] users").is_err(), "{bad} should be refused");
    }
    assert!(Grant::parse("god", "[admin] ldap_roles").unwrap_err().starts_with("[admin] ldap_roles: "));
}

#[test]
fn hosts_match_exactly_or_by_subdomain_wildcard() {
    assert!(host_matches("shop.example.com", "shop.example.com"));
    assert!(!host_matches("shop.example.com", "www.shop.example.com"));
    assert!(host_matches("*.example.com", "shop.example.com"));
    assert!(host_matches("*.example.com", "a.b.example.com"));
    assert!(!host_matches("*.example.com", "example.com"), "a wildcard doesn't cover the domain itself");
    assert!(!host_matches("*.example.com", "badexample.com"));
    let g = grant("operator@*.example.com");
    assert!(g.covers("Shop.Example.com:443"), "case and port don't matter");
    assert!(g.covers("*.example.com"), "a route's own pattern is covered by the same pattern");
    assert!(!g.covers("example.org"));
    assert!(Grant::global(Role::Viewer).covers("anything.test"));
}

#[test]
fn a_scoped_grant_allows_only_its_hosts() {
    let shop = Grants::one(grant("operator@shop.example.com"));
    let hosts = |h: &[&str]| Target::Hosts(h.iter().map(|s| s.to_string()).collect());
    assert!(shop.allows(Role::Operator, &hosts(&["shop.example.com"])));
    assert!(shop.allows(Role::Viewer, &hosts(&["shop.example.com"])));
    assert!(!shop.allows(Role::Admin, &hosts(&["shop.example.com"])), "not above its role");
    assert!(!shop.allows(Role::Operator, &hosts(&["shop.example.com", "blog.example.com"])), "every host must be covered");
    assert!(!shop.allows(Role::Viewer, &Target::Global), "nothing global");
    assert!(!shop.allows(Role::Viewer, &Target::Hosts(Vec::new())));
    assert!(shop.allows(Role::Viewer, &Target::Any));
    assert!(shop.scoped());
    assert_eq!(shop.label(), "operator@shop.example.com");
    assert_eq!(shop.hosts(), vec!["shop.example.com"]);
}

#[test]
fn a_global_grant_and_scoped_grants_combine() {
    let user = Grants(vec![grant("viewer"), grant("operator@shop.example.com"), grant("viewer@blog.example.com")]);
    assert!(user.allows(Role::Viewer, &Target::Global));
    assert!(!user.allows(Role::Operator, &Target::Global));
    assert!(user.allows(Role::Operator, &Target::Hosts(vec!["shop.example.com".into()])));
    assert!(!user.allows(Role::Operator, &Target::Hosts(vec!["blog.example.com".into()])));
    assert!(!user.scoped());
    assert_eq!(user.global_role(), Some(Role::Viewer));
    assert_eq!(user.top_role(), Role::Operator);
    assert_eq!(user.label(), "viewer, operator@shop.example.com", "scoped grants below the global role aren't shown");
    let admin = Grants(vec![grant("admin"), grant("operator@shop.example.com")]);
    assert_eq!(admin.label(), "admin");
    assert!(admin.allows(Role::Admin, &Target::Global));
    assert!(Grants::default().is_empty());
    assert!(!Grants::default().allows(Role::Viewer, &Target::Any));
}

#[test]
fn grant_maps_collect_every_matching_entry() {
    let map = parse_grant_map("rws-admins=admin, shop-team=operator@shop.example.com, ann@example.com=viewer, *=viewer@status.example.com", "[admin] ldap_roles").unwrap();
    let shop = grants_for(&map, None, &["Shop-Team".into()]);
    assert_eq!(shop.0, vec![grant("operator@shop.example.com"), grant("viewer@status.example.com")]);
    let ann = grants_for(&map, Some("ANN@example.com"), &[]);
    assert_eq!(ann.global_role(), Some(Role::Viewer));
    assert_eq!(grants_for(&map, None, &["rws-admins".into()]).global_role(), Some(Role::Admin));
    assert!(parse_grant_map("team", "x").is_err());
    assert!(parse_grant_map("team=operator@", "x").is_err());
    // Group names may contain '='; the grant after the last one is the role.
    let dn = parse_grant_map("cn=ops=operator", "x").unwrap();
    assert_eq!(dn[0].0, "cn=ops");
}

#[test]
fn caches_and_upstreams_take_the_hosts_of_their_routes() {
    let routes = vec![
        RouteScope { cache: "route:shop".into(), host: Some("Shop.Example.com".into()), upstream: Some("shop".into()) },
        RouteScope { cache: "route:shop-www".into(), host: Some("www.shop.example.com".into()), upstream: Some("shop".into()) },
        RouteScope { cache: "route:any".into(), host: None, upstream: Some("shared".into()) },
        RouteScope { cache: "route:blog".into(), host: Some("blog.example.com".into()), upstream: Some("shared".into()) },
    ];
    let cache = |name: &str| hosts_where(&routes, |r| r.cache == name);
    let upstream = |name: &str| hosts_where(&routes, |r| r.upstream.as_deref() == Some(name));
    assert_eq!(cache("route:shop"), Target::Hosts(vec!["shop.example.com".into()]));
    assert_eq!(upstream("shop"), Target::Hosts(vec!["shop.example.com".into(), "www.shop.example.com".into()]));
    assert_eq!(upstream("shared"), Target::Global, "a route for every host makes it global");
    assert_eq!(cache("route:any"), Target::Global);
    assert_eq!(cache("app"), Target::Global, "a cache no route has is global");
}

#[test]
fn hosts_are_normalized() {
    assert_eq!(normalize_host(" Shop.Example.COM:8443 "), "shop.example.com");
    assert_eq!(normalize_host("example.com."), "example.com");
    assert_eq!(normalize_host("[::1]:443"), "[::1]:443", "an IPv6 literal isn't cut at its colons");
}
