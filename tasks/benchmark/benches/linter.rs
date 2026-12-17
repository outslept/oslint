use std::time::Duration;

use oslint::project::{LintSettings, lint_source};
use oslint_benchmark::{
    BenchmarkId, Criterion, black_box, config_for, criterion_group, criterion_main, inputs,
};

fn bench_linter(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("linter");
    group.sample_size(10);
    group.warm_up_time(Duration::from_secs(1));
    group.measurement_time(Duration::from_secs(5));

    for file in inputs() {
        let id = BenchmarkId::from_parameter(&file.name);
        let source = file.source;
        let syntax = file.syntax;
        let config = config_for(syntax);

        group.bench_function(id, |b| {
            b.iter(|| {
                let linted = lint_source(
                    &source,
                    None,
                    &config,
                    LintSettings {
                        custom_syntax: Some(syntax),
                        ..LintSettings::default()
                    },
                );
                black_box(&linted);
            });
        });
    }

    group.finish();
}

criterion_group!(linter, bench_linter);
criterion_main!(linter);
