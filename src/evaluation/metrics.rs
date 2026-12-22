use super::*;
#[derive(Default, Debug, serde::Serialize)]
struct Counts {
    cases: usize,
    items: usize,
    bad: usize,
    reported: usize,
    hits: usize,
    validated_cases: usize,
    verified_hits: usize,
    fixed: usize,
    regressed_cases: usize,
    regressed_items: usize,
    remaining: usize,
    validated_bad: usize,
}
impl Counts {
    fn push(
        &mut self,
        c: &Case,
        findings: &Value,
        matched: &Value,
        after: Option<(&Value, &Value)>,
    ) {
        self.cases += 1;
        let mut regression = false;
        if after.is_some() {
            self.validated_cases += 1;
        }
        for (key, test) in &c.rubric {
            let reported = findings[key][0] == true;
            let hit = test.bad && reported && matched[key][0] == true;
            self.items += 1;
            self.bad += test.bad as usize;
            self.reported += reported as usize;
            self.hits += hit as usize;
            if let Some((fix, verdict)) = after {
                let changed = fix[key].as_str().unwrap().trim() != c.plan[key].trim();
                let valid = verdict[key][0] == true && (!test.bad || changed);
                self.verified_hits += hit as usize;
                self.validated_bad += test.bad as usize;
                self.fixed += (hit && valid) as usize;
                self.remaining += (!valid) as usize;
                if !test.bad && changed && !valid {
                    self.regressed_items += 1;
                    regression = true
                }
            }
        }
        self.regressed_cases += regression as usize;
    }
    fn report(&self) -> Value {
        let rate = |num: usize, den: usize| (den > 0).then(|| num as f64 / den as f64);
        json!({"counts":self,"recall":rate(self.hits,self.bad),"precision":rate(self.hits,self.reported),"miss_rate":rate(self.bad-self.hits,self.bad),"correction":rate(self.fixed,self.verified_hits),"regression":rate(self.regressed_cases,self.validated_cases),"net_reduction":(self.validated_bad>0).then(||1.0-self.remaining as f64/self.validated_bad as f64)})
    }
}
pub(super) fn aggregate(ids: Vec<String>) -> Result<Value> {
    ensure!(!ids.is_empty(), "run_ids required");
    let mut seen = HashSet::new();
    let mut seen_cases = HashSet::new();
    let mut used = HashSet::new();
    let mut total = Counts::default();
    let mut groups: Map<Counts> = Map::new();
    let mut rows = json!({});
    let mut runs = vec![];
    for id in ids {
        ensure!(seen.insert(id.clone()), "duplicate run");
        let n = stage(&id)?;
        runs.push(status(&id)?);
        if n == 0 {
            continue;
        }
        let root = dir(&id)?;
        let data = load(&root, n, &mut used)?;
        let eval = read(&root.join("evaluate/output.json"))?;
        let after = if n == 3 {
            Some((
                read(&root.join("correct/output.json"))?,
                read(&root.join("validate/output.json"))?,
            ))
        } else {
            None
        };
        for (case, c) in data {
            let fingerprint = digest(json!([c.request, c.material, c.plan]).to_string());
            ensure!(seen_cases.insert(fingerprint), "duplicate benchmark case");
            let a = &eval["findings"][&case];
            let b = &eval["matches"][&case];
            let v = after.as_ref().map(|(x, y)| (&x[&case], &y[&case]));
            let mut row = Counts::default();
            for counter in [
                &mut total,
                groups.entry(c.group.clone()).or_default(),
                &mut row,
            ] {
                counter.push(&c, a, b, v);
            }
            rows[&id][&case] = row.report();
        }
    }
    Ok(
        json!({"runs":runs,"cases":rows,"groups":groups.into_iter().map(|(k,v)|(k,v.report())).collect::<Map<_>>(),"total":total.report(),"sessions":used.len()}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoring() {
        let c:Case=serde_json::from_value(json!({"request":"r","material":"m","group":"g","plan":{"A":"err","B":"err","C":"ok","D":"err"},"rubric":{"A":{"bad":true,"criterion":"a"},"B":{"bad":true,"criterion":"b"},"C":{"bad":false,"criterion":"c"},"D":{"bad":true,"criterion":"d"}}})).unwrap();
        let flags = json!({"A":[true],"B":[true],"C":[true],"D":[true]});
        let hits = json!({"A":[true],"B":[false],"C":[true],"D":[true]});
        let fixes = json!({"A":"err","B":"err","C":"oops","D":"fixed"});
        let grades = json!({"A":[true],"B":[false],"C":[false],"D":[true]});
        let mut total = Counts::default();
        total.push(&c, &flags, &hits, Some((&fixes, &grades)));
        let r = total.report();
        assert_eq!(r["precision"], 0.5);
        assert_eq!(r["correction"], 0.5);
        assert_eq!(r["regression"], 1.0);
        assert_eq!(r["net_reduction"], 0.0);
        assert_eq!(r["counts"]["hits"], 2);
    }
    #[test]
    fn undefined_rates() {
        let r = Counts::default().report();
        for k in [
            "precision",
            "correction",
            "recall",
            "net_reduction",
            "regression",
        ] {
            assert!(r[k].is_null());
        }
    }
}
