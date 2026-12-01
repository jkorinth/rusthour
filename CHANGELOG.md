# Changelog

## [0.6.0](https://github.com/jkorinth/rusthour/compare/v0.5.0...v0.6.0) (2026-12-01)


### ⚠ BREAKING CHANGES

* **core:** `Driver` and `NewVehicle` gain a `gap` field.
* **core:** `Controller::decide` gains a `vs: &Vehicles` argument after `net`.

### Features

* **api:** convert a junction into a roundabout by a patch edit ([5d644e7](https://github.com/jkorinth/rusthour/commit/5d644e7a1a7fad6dd50071d609019b537368e076))
* **api:** metrics snapshot keyed by road and junction, and run --metrics ([bbc6834](https://github.com/jkorinth/rusthour/commit/bbc6834ba5d34c33281221a24f0b0e8764ec220f))
* **api:** network edits as serializable patches ([66af724](https://github.com/jkorinth/rusthour/commit/66af7242194b7d31721bc1f4fdef7f48f9251aab))
* **api:** scenario file type with map, run length, seeds, mixes, tuning and edits ([06c6bc6](https://github.com/jkorinth/rusthour/commit/06c6bc6f6349a3408c5f6a48fb7150ac3c796768))
* **api:** stable keys for network items ([5fc87ac](https://github.com/jkorinth/rusthour/commit/5fc87ac5fae2915ae53d8ee51efc97b406f4ebf2))
* **cli:** add run --duration and warn in compare below 5 seeds ([a44b437](https://github.com/jkorinth/rusthour/commit/a44b437388ccd3540d1e21b5f48e8afd7c2fc75a))
* **cli:** apply network patches with `run --patch` ([48e05d1](https://github.com/jkorinth/rusthour/commit/48e05d1605ab194eb2dac90a37f55e98a7a5dd98))
* **cli:** compare lists every edit and warns about cut-off roads ([37156a4](https://github.com/jkorinth/rusthour/commit/37156a4dbd181442aa85c683a6e2698ccf6f2942))
* **cli:** compare two multi-seed results ([a102a9e](https://github.com/jkorinth/rusthour/commit/a102a9ed7a18558c0f09a2d7e2ad0769b58085ab))
* **cli:** run --scenario reads a scenario file; options override it ([29ab7fb](https://github.com/jkorinth/rusthour/commit/29ab7fb3e26cc6d0a58f3186e935fa04242b3181))
* **cli:** run every seed of a scenario, with a summary across seeds ([d8ad411](https://github.com/jkorinth/rusthour/commit/d8ad4116d45f1d51185918ab98fdaea0fc855214))
* **core:** collect trip, road and movement metrics in stats ([e517c71](https://github.com/jkorinth/rusthour/commit/e517c71d8d8cab525a113a93b0f945c2b0a45d7f))
* **core:** give each driver a critical gap for roundabout entries ([4a8686d](https://github.com/jkorinth/rusthour/commit/4a8686d7301115b375dbdd11944b35b20dd8ff50))
* **core:** roundabout entries accept gaps in circulating traffic ([0963ac8](https://github.com/jkorinth/rusthour/commit/0963ac81abadbab9fbb0e9334e23d18b93d93cfb))
* **viz:** close or reopen both directions of a street at once ([1abbce6](https://github.com/jkorinth/rusthour/commit/1abbce66f46ff6f9788bbb0e925ea84566ebefe3))
* **viz:** edit junctions and roads, and save the edits as a patch ([cdeeec2](https://github.com/jkorinth/rusthour/commit/cdeeec29bfb05720a48152d227c9fd0e664eec76))
* **viz:** Undo takes back any change to the edit list, and off buttons look off ([fb8b362](https://github.com/jkorinth/rusthour/commit/fb8b3629ec0d3846cfcfda0f9a5bda527811de17))
* **viz:** warnings name roads by street, with the OSM key beside it, and get more room ([d8cdfa0](https://github.com/jkorinth/rusthour/commit/d8cdfa0d6725310ff2f2d1cf25a0d4f402373211))


### Bug Fixes

* **api:** clearer patch errors, and no roundabout on a ring ([515386a](https://github.com/jkorinth/rusthour/commit/515386a03d3b0707199c190ddc69ac6c9859f68b))
* **api:** the cut-off warning names only the closures that cut roads off ([f46a6cf](https://github.com/jkorinth/rusthour/commit/f46a6cf92abc1df066ab9c95e181fd7eb2c3e123))
* **cli:** drop vehicle-hours from compare, no effect size without spread ([5ff3ca1](https://github.com/jkorinth/rusthour/commit/5ff3ca11bcbfc7c32c2f018bb205657915909c8b))
* **cli:** reject a zero duration, compact --metrics output, exit 2 on bad files ([ed776a8](https://github.com/jkorinth/rusthour/commit/ed776a8b088a0ab978226885395d895f5dd9408d))
* **viz:** an edit with an all-zero mix restarts with the mix the panel shows ([44acb8c](https://github.com/jkorinth/rusthour/commit/44acb8ceded8ed0c326b7611f30694d0082cd72b))
* **viz:** don't save failing edits; comment saved edits and show where they went ([117b056](https://github.com/jkorinth/rusthour/commit/117b0568a7a67ca6ad4e25427d61e763a35a6d37))
* **viz:** long junction names wrap in the panel title ([b9f7469](https://github.com/jkorinth/rusthour/commit/b9f74693be67f4294ec0b5377e4edb229c559850))


### Performance Improvements

* **core:** check a lane head's road end without loading its route ([7574093](https://github.com/jkorinth/rusthour/commit/7574093da822b28dc61a6f8ef4ae20cd62bbf9a9))
* **core:** find a road's movement by a short scan ([4873e5f](https://github.com/jkorinth/rusthour/commit/4873e5fafd42785720e0f5f800ca352c9b8ffc99))
* **core:** look up each approach's arm, rank and exit once per decision ([139ac7d](https://github.com/jkorinth/rusthour/commit/139ac7d735891176d7a7f3699235fac621126699))
* **core:** read each lane's road once in the acceleration phase ([8887697](https://github.com/jkorinth/rusthour/commit/888769703f32745f40a5ecb173ef8e8ec5e0b02f))
* **core:** reuse the head's next lane from the decision phase ([1ae813a](https://github.com/jkorinth/rusthour/commit/1ae813a2662fa1fa3aa58439ead90f932595fc18))
* **core:** skip the entry-lane search when the default lane is allowed ([b30ded8](https://github.com/jkorinth/rusthour/commit/b30ded8f74deed4d94d538cc9da54aaa0657d33b))
* **core:** skip the priority rule at nodes with no head in reach ([ca1cc37](https://github.com/jkorinth/rusthour/commit/ca1cc373c81899d13afc2f6fc81a9c1791e2737e))
* **core:** weigh a lane change only when a side has room ([ffdfac3](https://github.com/jkorinth/rusthour/commit/ffdfac38bc3ba526c4dc378cda75917188bf4622))


### Code Refactoring

* **core:** controllers read the vehicle state ([53030a2](https://github.com/jkorinth/rusthour/commit/53030a280044b6681bcd2eeefe6f255ce902fd47))

## [0.5.0](https://github.com/jkorinth/rusthour/compare/v0.4.0...v0.5.0) (2026-11-21)


### ⚠ BREAKING CHANGES

* **api:** matches on DriverProfile and VehicleClass outside rusthour-api need a wildcard arm.
* **core:** `Config` has a new field `tuning` and, as it holds floats, no longer implements `Eq`.
* **api:** `DriverInfo` has five new fields, so Rust code that builds it with a struct literal must set them.
* **core:** `Config` (re-exported by `rusthour-api`) has two new fields, so Rust code that builds it with a struct literal and without
* **api:** `VehicleInfo` has a new field `class`, so Rust code that builds it with a struct literal must set it.
* **api:** DriverInfo has a new public field, profile, so code that builds a DriverInfo literal must set it.

### Features

* **api:** add VehicleClass::length_m next to width_m ([4cb648c](https://github.com/jkorinth/rusthour/commit/4cb648c3c337f1899a0ec3f372a7235fc8060ca5))
* **api:** let driver profiles and vehicle classes grow ([19b8972](https://github.com/jkorinth/rusthour/commit/19b89721122d1221f7514d832ad64d0564270a73))
* **api:** show each vehicle's class in the snapshot and inspect info ([31439b1](https://github.com/jkorinth/rusthour/commit/31439b1180a88c37fff3d2810cc251dbf315cf60))
* **api:** show each vehicle's driver profile in the snapshot and inspect info ([3631d12](https://github.com/jkorinth/rusthour/commit/3631d12776fa07a2296773e0aa982408fbfe7393))
* **api:** show the class, profile and lane-change parameters of a vehicle ([2138fc9](https://github.com/jkorinth/rusthour/commit/2138fc99911f4d115151155006fdac1694d04eca))
* **api:** validate and parse the driver and fleet mix ([9246be0](https://github.com/jkorinth/rusthour/commit/9246be016aad22c186de88c970dbb0074afb6086))
* **api:** validate each driver profile's tuning ([63fdc9e](https://github.com/jkorinth/rusthour/commit/63fdc9ecf4ee41800202a69261da244742f0ad07))
* **cli:** set the driver and fleet mix with --drivers and --fleet ([f6153d8](https://github.com/jkorinth/rusthour/commit/f6153d88d9dd61ac94347a71d26cf06384c92f9a))
* **core:** add car, van, truck and bus vehicle classes ([269c6c5](https://github.com/jkorinth/rusthour/commit/269c6c5b91b7dd8dc26c9931bea9cdb6d56ed2b2))
* **core:** calibrate routing delay priors and turn costs to measured junction delays ([26a9372](https://github.com/jkorinth/rusthour/commit/26a9372597c45eddc3522e1acf863948b62130b9))
* **core:** give drivers aggressive, normal, cautious or erratic profiles ([2982c1a](https://github.com/jkorinth/rusthour/commit/2982c1a81d643a06ad392ecf4e1c50a1b0dc2ebe))
* **core:** take the driver and vehicle mix from the run config ([415850d](https://github.com/jkorinth/rusthour/commit/415850d3f1de5ef926bd2a60e694022e69112664))
* **core:** tune each driver profile's parameters per run ([6196f4c](https://github.com/jkorinth/rusthour/commit/6196f4cd712916c27cc75a0f0d28dc68b37beb16))
* **viz:** colour vehicles by speed, driver profile or vehicle class ([d6a0b6d](https://github.com/jkorinth/rusthour/commit/d6a0b6d81190ffa30dd9534e0a97fc9220e6f9fa))
* **viz:** draw trucks and buses as wide as they are ([084b665](https://github.com/jkorinth/rusthour/commit/084b665a824570d12178dc78155f161915a3830d))
* **viz:** edit each driver profile's parameters in the controls ([9da937c](https://github.com/jkorinth/rusthour/commit/9da937c9c42da3c5b337f75d93dc8cbce873e723))
* **viz:** give the speed, driver and vehicle colours their own palettes ([2795323](https://github.com/jkorinth/rusthour/commit/27953234247c3ab1de89f45ba316feaa2b4fd0e5))
* **viz:** name the git commit in local builds' label, also on the error screen ([dcfadc4](https://github.com/jkorinth/rusthour/commit/dcfadc420a23c9b37057ac346b88d33e1e53ae9b))
* **viz:** open the viewer on a road with --road &lt;id&gt; or ?road=&lt;id&gt; ([257cf5b](https://github.com/jkorinth/rusthour/commit/257cf5b4edf8a5046cb94a6cb3b2614f384edddb))
* **viz:** outline the selected road boldly, closed and on a dark halo ([e546a74](https://github.com/jkorinth/rusthour/commit/e546a745c1b4404e20319b43cccd881e2da3ef5a))
* **viz:** set the driver and fleet mix in the controls ([c3f1714](https://github.com/jkorinth/rusthour/commit/c3f17147389f88cc78d53dd5a789d5cb99316684))
* **viz:** wrap the controls into two rows on narrow screens ([3e1a8f6](https://github.com/jkorinth/rusthour/commit/3e1a8f6152bf66c3407a2be20896ec83b26927c4))


### Bug Fixes

* **api:** report a share too large for a number as out of range, not "got inf" ([290b3fb](https://github.com/jkorinth/rusthour/commit/290b3fb6c8f98580b91717f3d2e0ef779ea2eecb))
* **cli:** don't make --steps look required when --map is missing ([49c4584](https://github.com/jkorinth/rusthour/commit/49c45844ac5627b116e45c3d5491fd18de50f0ef))
* **core:** a standing tail gives a standing head no early room ([8ccef19](https://github.com/jkorinth/rusthour/commit/8ccef195a05f9280937fe22650d8df2ea05401ba))
* **core:** count on a departing tail in the room check ([3ad7b4f](https://github.com/jkorinth/rusthour/commit/3ad7b4fe40767593630bb41627833e259fb6f52b))
* **core:** new trips yield to vehicles about to enter their road ([42eab12](https://github.com/jkorinth/rusthour/commit/42eab1299dba3875ad8b80462022347f60e710f1))
* **core:** waive priority to an overdue head in a jam ([719ad55](https://github.com/jkorinth/rusthour/commit/719ad55a42c21f9e47c894a98e4b74c52a2980fb))
* **viz:** keep the route line in the vehicle's lane across road joins ([dcfc935](https://github.com/jkorinth/rusthour/commit/dcfc935de19296a703c3fcdf7373ad5225955e28))
* **viz:** refuse Reset with an all-zero mix, and tidy the panels from the M4 trial ([f750142](https://github.com/jkorinth/rusthour/commit/f75014272eb6bc126545beea11b14f3d3fe44fcf))
* **viz:** show the follow hint by the speed reached, not the speed set ([588b98a](https://github.com/jkorinth/rusthour/commit/588b98afbda0e550495792598646d293871c6880))


### Performance Improvements

* **core:** bound A* by landmarks on the current costs ([7cbaff1](https://github.com/jkorinth/rusthour/commit/7cbaff1b5eba37fc3294a70c78b4dddd0e30f4cc))

## [0.4.0](https://github.com/jkorinth/rusthour/compare/v0.3.0...v0.4.0) (2026-11-17)


### ⚠ BREAKING CHANGES

* **api:** `Placement::place` takes `lane: f32` instead of `u8`; pass `f32::from(lane)`. The wire format only gains a field.
* **api:** `NETWORK_SCHEMA_VERSION` is 4, so schema-3 `.rhnet` maps must be re-imported, and `Road` has four new fields. JSON networks without them still load.
* **api:** Status has two new fields, Simulation has a new required method, and PROTOCOL_VERSION is 3.

### Features

* **api:** add road class, priority roads, end controls and turn lanes (network schema 4) ([be9760c](https://github.com/jkorinth/rusthour/commit/be9760cd3394c0f4bb768aeafaf5600cda7c4999))
* **api:** inspect a vehicle or road ([2fb74e0](https://github.com/jkorinth/rusthour/commit/2fb74e04a0ac67abd752c2a6e8d86e9d41729d5e))
* **api:** lane shift in the vehicle snapshot for lane-change animation ([5f7fd29](https://github.com/jkorinth/rusthour/commit/5f7fd29524da0c70a1d98b697c40b6bdb70e28db))
* **api:** report arrivals and stuck removals, per road ([a7a1869](https://github.com/jkorinth/rusthour/commit/a7a1869003a1efb5e1d7c7332e2913624a215993))
* **cli:** print removals per arrival and report the roads with stuck removals ([b891938](https://github.com/jkorinth/rusthour/commit/b891938ea0c53a4dd66716ac863f0c0ec075a470))
* **core:** count arrivals and stuck removals per road, exempt ring heads from no room ([fc84989](https://github.com/jkorinth/rusthour/commit/fc849899014beee73d5b029057e61765ff53cee2))
* **core:** fixed-time traffic signals ([bd80852](https://github.com/jkorinth/rusthour/commit/bd80852f10ace212668d2431638aabd034db046b))
* **core:** insert vehicles mid-lane and move them between lanes ([f9d5e71](https://github.com/jkorinth/rusthour/commit/f9d5e71ce10f9e00f18ef2762f5f5a63ec50e82d))
* **core:** lane choice ahead of intersections ([37c0794](https://github.com/jkorinth/rusthour/commit/37c0794e9f7e3359ae6af1bfc47f5302dc3627d0))
* **core:** lane sets per movement, entry lanes on transfer, zipper at lane drops ([573b095](https://github.com/jkorinth/rusthour/commit/573b095d46e3babf22ee461d349a7247b4724245))
* **core:** MOBIL lane changing with keep-right and no passing on the right ([a225d5e](https://github.com/jkorinth/rusthour/commit/a225d5e55793a7bad84b3e9e82dace6bbc275287))
* **core:** right of way from signs, priority roads and road class ([a6acbc1](https://github.com/jkorinth/rusthour/commit/a6acbc1499d188a0df97d4eade8de5d90ac1163e))
* **core:** turn costs and per-movement delays in routing ([1604aaf](https://github.com/jkorinth/rusthour/commit/1604aaf4b5d728d4e4b56a7bff652815b5737629))
* **core:** wait reasons and recent exits for inspection ([b037b92](https://github.com/jkorinth/rusthour/commit/b037b9204593577eaf019de976a49e5e169270c3))
* **import:** read right of way from the map and report it ([be92002](https://github.com/jkorinth/rusthour/commit/be920020559c92939b7b1a7ffaf5bc2883a22799))
* **viz:** lane dividers, signal bars, signs, scale bar and zoom limits ([33ed279](https://github.com/jkorinth/rusthour/commit/33ed279b0cc3f3a9eaf9cfe99e57f0747faf59c8))
* **viz:** select a vehicle or road, inspect it and follow it ([23e1caa](https://github.com/jkorinth/rusthour/commit/23e1caab447238683b949154a98e7d7fce36633b))
* **viz:** show arrivals and stuck removals, and tint the roads that gridlock ([e7ec207](https://github.com/jkorinth/rusthour/commit/e7ec2074195bc0be8b110717dfb8d84ca3011c26))
* **viz:** show the version, build kind and commit ([580bd47](https://github.com/jkorinth/rusthour/commit/580bd4730675a6284f8c7bc954458fe7b4ae292f))


### Bug Fixes

* **api:** reject a step length outside 1 to 1000 ms when loading a network ([74b84b9](https://github.com/jkorinth/rusthour/commit/74b84b93b37673ddeefe04597a312e0a642af1e8))
* **cli:** reject a --dt-ms outside 1 to 1000 ([877b64f](https://github.com/jkorinth/rusthour/commit/877b64f10c5ccc49463cb1cc16bd38e20b1adde7))
* **core:** don't yield between lanes entering different lanes of one road ([9565c41](https://github.com/jkorinth/rusthour/commit/9565c414d2b1b8d6abfe1842cf30de3c8c4c9e1f))
* **core:** let cars merge into dense lanes before the line ([ee79dde](https://github.com/jkorinth/rusthour/commit/ee79dde9efec8acfad739fafcd9cb4c9190d7516))
* **core:** make a lane change to the current lane a no-op ([e17630f](https://github.com/jkorinth/rusthour/commit/e17630f3a516b70aee3877b1e17817a3ece3e61c))
* **core:** match turn-lane arrows to movements in order at straight forks ([1110aba](https://github.com/jkorinth/rusthour/commit/1110aba4f5c0470c47095dce0e47a175d6f919af))
* **core:** pick the turn lane where a road widens before a junction ([6d00b01](https://github.com/jkorinth/rusthour/commit/6d00b014d8e4b49de599a45c07cbf908ce06362c))
* **viz:** keep through lanes straight across left-turn pockets ([04d3bd0](https://github.com/jkorinth/rusthour/commit/04d3bd0e74052abe65165dcb7af3f91596bf0c04))
* **viz:** neutral signals by the speed reached, finer scroll zoom ([5335e71](https://github.com/jkorinth/rusthour/commit/5335e71ca7c8443ea512af0fe82ff7d38be9cac1))
* **viz:** say which schema a map has when the viewer can't read it ([85b9e1b](https://github.com/jkorinth/rusthour/commit/85b9e1bc3bce6afd05681c49e3a0ff79bb96f6e4))
* **viz:** selection panel grows to its content and opens at the top ([67d238c](https://github.com/jkorinth/rusthour/commit/67d238c80de31648c78a83a30ecb5f1d5da5884e))
* **viz:** show the road id and OSM way, and why a free car is slow ([366fe26](https://github.com/jkorinth/rusthour/commit/366fe26db0f86b51e425cf7a39886fe99d99e14b))
* **viz:** steady controls width, shortcut list below the controls ([5e5fc1d](https://github.com/jkorinth/rusthour/commit/5e5fc1d0c26ce72f9b962aaa4f4db3254020fbf2))


### Performance Improvements

* **core:** skip the deadlock search and one-lane entry lookups in the step ([d78aee2](https://github.com/jkorinth/rusthour/commit/d78aee24d6e238bff6476734ed1249768568d618))

## [0.3.0](https://github.com/jkorinth/rusthour/compare/v0.2.0...v0.3.0) (2026-11-08)


### ⚠ BREAKING CHANGES

* **api:** `Status::state_hash` is removed (use `Simulation::state_hash`), `Simulation` has two new required methods, and `PROTOCOL_VERSION` is 2.
* **api:** NETWORK_SCHEMA_VERSION is 3 and Road has a new roundabout field; .rhnet maps of schema 2 must be rebuilt.

### Features

* **api:** Pacer for real-time stepping ([5dc8ca7](https://github.com/jkorinth/rusthour/commit/5dc8ca7d97feca90e4cb31cb6d956f40d6e339b2))
* **api:** road headings and roundabout flag, network schema 3 ([0999138](https://github.com/jkorinth/rusthour/commit/09991386e558a23c41ad50a6c3143173282c99ac))
* **api:** stream vehicle snapshots and move the state hash out of Status ([07641d3](https://github.com/jkorinth/rusthour/commit/07641d3b79c0fb1698ebc902d782f890bc324e48))
* **api:** tell whether a road has a twin, so frontends draw it shifted ([9572eef](https://github.com/jkorinth/rusthour/commit/9572eef6c940f55909a6f31807239c4ceb0e5df3))
* **api:** vehicle snapshot types and Placement ([e23975e](https://github.com/jkorinth/rusthour/commit/e23975e0ccf756735b9b751e4c06feff83067cd9))
* **cli:** run on a map with --map and --vehicles ([ca40c7d](https://github.com/jkorinth/rusthour/commit/ca40c7d410737f19ed522e421f0c6d9a0bb823b4))
* **core:** A* routing and random origin–destination demand ([7cdf529](https://github.com/jkorinth/rusthour/commit/7cdf529a7de7ac43df13508a9b62f070c50a0915))
* **core:** IDM car-following acceleration ([b6700ee](https://github.com/jkorinth/rusthour/commit/b6700ee4d35db717a85161592c7e1c29cc542c65))
* **core:** one random stream per subsystem ([bd99e8d](https://github.com/jkorinth/rusthour/commit/bd99e8de9e8759e20e9c8f31d23b788d70278b70))
* **core:** priority rule for intersections and roundabouts ([cde4f84](https://github.com/jkorinth/rusthour/commit/cde4f846991d16bce93d0ebb3116231a83c93e64))
* **core:** remove vehicles stuck for five minutes ([c45a235](https://github.com/jkorinth/rusthour/commit/c45a235bd8e9d4e4424152cf4c940d2a940ec3f8))
* **core:** route on current travel times and reroute vehicles under way ([257d15b](https://github.com/jkorinth/rusthour/commit/257d15b25fbea4e70375105808e393208ee46794))
* **core:** spawn random demand trips through the router each step ([ad39137](https://github.com/jkorinth/rusthour/commit/ad39137a3e98b92ddc810eff60b24d09abaac596))
* **core:** step pipeline with IDM, integration, road transfers and arrivals ([23ffbed](https://github.com/jkorinth/rusthour/commit/23ffbeda264457ed86a2e056a74c27c0aa540751))
* **core:** vehicle store with generational slots and per-lane sorted lists ([a30fe13](https://github.com/jkorinth/rusthour/commit/a30fe13e283a0f4b3f26bccbf836856fcc4bce35))
* **core:** yield at intersections and stop at the line when told to ([e74936c](https://github.com/jkorinth/rusthour/commit/e74936cb38ae19d84dc182f5d52cd3465a7d14f1))
* **import:** set roundabout from junction=roundabout|circular ([dc466bd](https://github.com/jkorinth/rusthour/commit/dc466bdb52cf7f96c7b996220bb0c91f246821b3))
* **viz:** animate vehicles with play, pause, step and a speed slider ([8358007](https://github.com/jkorinth/rusthour/commit/8358007439ec2b4c81f31418ffa5c3f71f6848c6))


### Bug Fixes

* **core:** document IDM gap and desired-speed contract, test gap monotonicity ([68da855](https://github.com/jkorinth/rusthour/commit/68da855040805c6ff065c5986827674254564a90))
* **core:** don't let a car with no room ahead hold the junction ([5fa8122](https://github.com/jkorinth/rusthour/commit/5fa8122caa5fb91487d8a0e94bf41f7020416e29))
* **core:** give the vehicle test roads the new heading fields ([cf9f081](https://github.com/jkorinth/rusthour/commit/cf9f0816a07626ffe17fffc4deaf1c5dc2cecacf))
* **viz:** start with one vehicle per 60 m of road ([33257d4](https://github.com/jkorinth/rusthour/commit/33257d40e6a70abe7d35ee9d04798015f1d2d889))


### Performance Improvements

* **core:** add criterion benchmarks for stepping and routing ([2fc5ead](https://github.com/jkorinth/rusthour/commit/2fc5ead1e157da824b0b7f30081684e8d62d4d3e))
* **core:** pre-reserve each road's pending-trip queue ([cbfdc29](https://github.com/jkorinth/rusthour/commit/cbfdc29585767d2284393c927cd7a72d17211da4))
* **core:** size route buffers by the longest route so far ([c6d7779](https://github.com/jkorinth/rusthour/commit/c6d77795951400e76f814c2f0fd9c7b87825596c))

## [0.2.0](https://github.com/jkorinth/rusthour/compare/v0.1.0...v0.2.0) (2026-10-22)


### Features

* **api:** add network data types, validated loading and a geometry query ([474406e](https://github.com/jkorinth/rusthour/commit/474406e7b0be5f6f712772725767c07e7a515666))
* **api:** add OSM source references and street names to network items ([5b356c5](https://github.com/jkorinth/rusthour/commit/5b356c597ea6fa9e3b3d27f18e7f62583789266f))
* **core:** add a static road network and include it in the state hash ([ff5842a](https://github.com/jkorinth/rusthour/commit/ff5842a2dc58bf9c96809c1943aa8cbfa3393a4a))
* **data:** build .rhnet maps in the assets workflow ([8094ef0](https://github.com/jkorinth/rusthour/commit/8094ef0b9783f9b463db54b0f177685c6866884f))
* **data:** publish sample map extracts as assets-* pre-releases ([4085fb2](https://github.com/jkorinth/rusthour/commit/4085fb270b15b7d8588a2c79066ca3276e753fd9))
* **import:** add the .rhnet map asset format ([4c76b12](https://github.com/jkorinth/rusthour/commit/4c76b12fbd97bd762a9d74316dfb07411b687bfb))
* **import:** drop road islands not connected to the area's center ([af7521c](https://github.com/jkorinth/rusthour/commit/af7521c0e6e961b2e45019b49a1403ae2bd2d04b))
* **import:** import OSM extracts into networks with a rusthour-import binary ([723403d](https://github.com/jkorinth/rusthour/commit/723403d291916f9cfbb4d23603265cabff44bdd5))
* **viz:** frame-time and startup overlay ([a1027e0](https://github.com/jkorinth/rusthour/commit/a1027e066c893440940e85880cfd75bbbae2cdb0))
* **viz:** load .rhnet maps with progress and errors ([28ea565](https://github.com/jkorinth/rusthour/commit/28ea5658d4470ae5edbbda59ea8ec500bb95c656))
* **viz:** pan with middle button and Shift-drag ([131ae48](https://github.com/jkorinth/rusthour/commit/131ae480d767dda869a5095c5298d9d030db5bc3))
* **viz:** render the road network with pan and zoom ([539b40a](https://github.com/jkorinth/rusthour/commit/539b40acb056a97c77b7c11652b667d84b887d76))
* **viz:** street-name labels ([ac2e530](https://github.com/jkorinth/rusthour/commit/ac2e530d2777fc9b157e16eb9bd2c846c35ea96e))
* **viz:** switch maps from a selector listing the site's maps ([2d28ed2](https://github.com/jkorinth/rusthour/commit/2d28ed25ab743353e036e6636c189ec29749822d))


### Bug Fixes

* **ci:** keep the OSM data's date in the cut area extracts ([36ba86f](https://github.com/jkorinth/rusthour/commit/36ba86fa03cbce044c10469206e4cfe3e3044fea))
* **ci:** pass ?map= through the site's version page ([6857e66](https://github.com/jkorinth/rusthour/commit/6857e6657bd8273f5107041f4727c394a48b7870))
* **viz:** hide an unknown map data date ([827b4df](https://github.com/jkorinth/rusthour/commit/827b4df26b7461737224a4611ed404bed8318d70))
* **viz:** stop the viewer freezing on the first map drag ([3796cc8](https://github.com/jkorinth/rusthour/commit/3796cc8a3e4d390dcbe628c4aaef81c709d0e8dd))
* **viz:** zoom faster, fit around the overlays and keep UI-zoom keys free ([6fcd736](https://github.com/jkorinth/rusthour/commit/6fcd736486b5478f6e2e2f5c8c5ed7ff66a2c1b4))

## 0.1.0 (2026-10-21)


### Features

* scaffold workspace with deterministic core engine ([36926ac](https://github.com/jkorinth/rusthour/commit/36926ac29cbfd6d6e74ad00c0c175f91ec4e4dd5))
