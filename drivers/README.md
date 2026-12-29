# JDBC 드라이버

이 폴더의 jar는 형상관리에서 제외한다. 새로 내려받은 소스로 빌드할 때는 아래 파일을 이 폴더에 넣는다.

| 파일 | SHA-256 |
|---|---|
| cubrid-jdbc-11.3.2.0053.jar | `ab8ab5632382a3042c0f354dd903d53b4f15c67b462afbeddb4edcf0bf43ad1f` |
| mariadb-java-client-3.5.11.jar | `42604178b9e57ec08ee0035079961516f086e455d0141f0b22c6eff29fb2fff4` |
| mysql-connector-j-9.7.0.jar | `0353648eaa1c91e0f4020c959abf756bc866ffd583df22ae6b6f6e0cbd43eb44` |
| ojdbc11-23.26.4.0.0.jar | `df977e9291499cd4ceee7d577462c285987dd2ad0216637c0865eb98956a9e6e` |
| orai18n-23.26.4.0.0.jar | `684a2e3469cdfdf96275ebe0d548b5366d8ec511de1ba36b13920d7afe0b084b` |
| postgresql-42.7.15.jar | `9776fca62dfc84f312d5c1aff9791f6f3cf56d518a8eca4a3a8dca7a95ef8881` |
| tibero5-jdbc.jar | `dce27450bd8ea0f045b4da23c5c04a181c51fee1b4f9dfab2e183c0bcd3d1e69` |
| tibero7-jdbc.jar | `561f09bc8cd8eb04ab11fc3eb5f411ee773b8dc54e891c40bd4d4e27ee2ce582` |

MySQL, MariaDB, CUBRID 드라이버는 Maven Central에서 받는다: `com.mysql:mysql-connector-j:9.7.0`, `org.mariadb.jdbc:mariadb-java-client:3.5.11`, `org.cubrid:cubrid-jdbc:11.3.2.0053`
