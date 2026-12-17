//! The Loja's PackageKit client against the fake PackageKit on a private bus: what it asks (only
//! reading) and what it makes of the answers. Never the machine's PackageKit.

#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_bus/mod.rs"]
mod private_bus;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_objects/mod.rs"]
mod private_objects;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_packagekit/mod.rs"]
mod private_packagekit;

use koema_loja::packagekit::{Client, Failure};
use private_packagekit::{Package, Packagekit};

fn in_a_loop<T>(future: impl std::future::Future<Output = T>) -> T {
    let context = glib::MainContext::new();
    context.with_thread_default(|| context.block_on(future)).unwrap()
}

#[test]
fn it_lists_the_installed_packages_searches_by_name_and_reads_the_sizes_and_only_reads() {
    let bus = private_bus::Bus::start("loja-packagekit");
    let fake = Packagekit::start(&bus.address, vec![]);
    fake.script.lock().unwrap().packages = vec![
        Package::listed("git", "2.50.0-1", 30_000_000, true),
        Package::listed("htop", "3.4.1-1", 400_000, false),
        Package::listed("cantiga", "1.2-1", 9_000_000, true),
    ];
    let (installed, found, sizes, nothing) = in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let installed = client.installed().await.unwrap();
        let found = client.search_names("ht").await.unwrap();
        let ids = installed.iter().map(|p| p.id.clone()).collect();
        let sizes = client.sizes(ids).await.unwrap();
        let nothing = client.search_names("zzzz").await.unwrap();
        (installed, found, sizes, nothing)
    });
    let names: Vec<&str> = installed.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["git", "cantiga"]);
    assert!(installed.iter().all(|p| p.installed));
    assert_eq!(installed[0].version, "2.50.0-1");
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].name.as_str(), found[0].installed), ("htop", false));
    assert!(nothing.is_empty());
    assert_eq!(sizes[&installed[0].id].installed, 90_000_000);
    // it asked, and only what reads
    let asked: Vec<String> = fake.asked().into_iter().map(|a| a.method).collect();
    for method in &asked {
        assert!(["SetHints", "GetPackages", "SearchNames", "GetDetails"].contains(&method.as_str()), "{asked:?}");
    }
    assert_eq!(fake.asked_of("SearchNames")[0].values, ["ht"]);
    assert_eq!(fake.asked_of("GetPackages")[0].flags, 1 << 2);
}

#[test]
fn without_packagekit_on_the_bus_it_says_absent() {
    let bus = private_bus::Bus::start("loja-packagekit-absent");
    let answer = in_a_loop(async { Client::new(Some(bus.connect())).installed().await });
    assert_eq!(answer, Err(Failure::Absent));
    assert_eq!(in_a_loop(async { Client::new(None).installed().await }), Err(Failure::Absent));
}

#[test]
fn if_packagekit_goes_away_in_the_middle_of_a_transaction_the_answer_is_absent() {
    let bus = private_bus::Bus::start("loja-packagekit-dies");
    let fake = Packagekit::start(&bus.address, vec![]);
    fake.script.lock().unwrap().hold_packages = true;
    let answer = in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        // once the fake has the call, it is gone and says nothing more
        glib::spawn_future_local(async move {
            while fake.asked_of("GetPackages").is_empty() {
                glib::timeout_future(std::time::Duration::from_millis(20)).await;
            }
            fake.service.quit();
        });
        client.installed().await
    });
    assert_eq!(answer, Err(Failure::Absent));
}

#[test]
fn a_package_says_the_repository_it_is_in() {
    let (arch, ours) = (Package::listed_in("a", "1", 1, true, "extra"), Package::listed_in("b", "1", 1, false, "koema"));
    let seen = |p: &Package| koema_loja::packagekit::Package {
        id: p.id.clone(),
        name: String::new(),
        version: String::new(),
        summary: String::new(),
        installed: false,
        info: 0,
    };
    assert_eq!((seen(&arch).repo(), seen(&ours).repo()), ("extra", "koema"));
}
